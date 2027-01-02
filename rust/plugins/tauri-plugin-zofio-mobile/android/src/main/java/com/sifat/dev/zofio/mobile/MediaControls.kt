package com.sifat.dev.zofio.mobile

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.drawable.Icon
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import java.util.concurrent.Executors

private const val CHANNEL = "playback"
private const val NOTIFICATION = 1
private const val PICTURE_SIZE = 512

/** How long the notification stays after pausing. */
private const val PAUSED_TIME_MS = 10 * 60 * 1000L

/**
 * Connects the player with the notification, lock screen, headphones, and other apps' sound.
 *
 * It only shows what the player says and passes on what the user wants: the player decides.
 * Use it on the main thread.
 */
internal class MediaControls(
    private val context: Context,
    private val send: (event: String, positionMs: Long?) -> Unit,
) {
    private val main = Handler(Looper.getMainLooper())
    private val pictureLoader = Executors.newSingleThreadExecutor()
    private val audio = context.getSystemService(AudioManager::class.java)
    private val wakeLock = context.getSystemService(PowerManager::class.java)
        .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "zofio:playback")

    /** Without it, phones let the Wi-Fi sleep soon after the screen. */
    @Suppress("DEPRECATION") // Its successor works only while the screen is on.
    private val wifiLock = context.getSystemService(WifiManager::class.java)
        .createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "zofio:radio")
        .apply { setReferenceCounted(false) }

    private var now = NowPlaying()
    private var isPlaying = false
    private var picture: Bitmap? = null
    private var pictureFile: String? = null
    private var service: MusicService? = null
    private var isStarting = false

    private val openApp: PendingIntent? =
        context.packageManager.getLaunchIntentForPackage(context.packageName)
            ?.let { PendingIntent.getActivity(context, 0, it, PendingIntent.FLAG_IMMUTABLE) }

    private val session = MediaSession(context, "ZOFIO").apply {
        setSessionActivity(openApp)
        setCallback(
            object : MediaSession.Callback() {
                override fun onPlay() = press(PLAY)
                override fun onPause() = press(PAUSE)
                override fun onSkipToNext() = press(NEXT)
                override fun onSkipToPrevious() = press(PREVIOUS)
                override fun onStop() = press(STOP)
                override fun onSeekTo(position: Long) = send("seek", position)
            },
            main,
        )
    }

    init {
        val channel =
            NotificationChannel(CHANNEL, "Playback", NotificationManager.IMPORTANCE_LOW)
        channel.setShowBadge(false)
        context.getSystemService(NotificationManager::class.java)
            .createNotificationChannel(channel)
    }

    fun press(button: String) {
        resumeAfterInterruption = false
        send(button, null)
    }

    fun update(next: NowPlaying) {
        now = next
        if (next.status == NowPlaying.STOPPED) {
            setPlaying(false)
            wifiLock.release()
            hide()
            return
        }
        val wantsToPlay = next.status == NowPlaying.PLAYING
        if (wantsToPlay && !takeFocus()) {
            // Another app needs the sound for itself, such as during a call.
            send(PAUSE, null)
        }
        setPlaying(wantsToPlay)
        if (isPlaying && next.live) wifiLock.acquire() else wifiLock.release()
        loadPicture(next.artwork)
        show()
    }

    /** Ends everything. This object cannot be used afterwards. */
    fun close() {
        setPlaying(false)
        wifiLock.release()
        hide()
        session.release()
        pictureLoader.shutdown()
        current = null
    }

    // --- Playing in the background ---

    fun attach(started: MusicService) {
        service = started
        isStarting = false
        // Android requires this soon after starting, even if playback has ended since.
        started.show(notification())
        if (now.status == NowPlaying.STOPPED) hide()
    }

    fun detach(ended: MusicService) {
        if (service === ended) service = null
    }

    private fun MusicService.show(notification: Notification) {
        if (Build.VERSION.SDK_INT >= 29) {
            val type = ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK
            startForeground(NOTIFICATION, notification, type)
        } else {
            startForeground(NOTIFICATION, notification)
        }
    }

    private val hideAfterPause = Runnable { hide() }

    private fun setPlaying(playing: Boolean) {
        if (playing == isPlaying) return
        isPlaying = playing
        if (playing) {
            main.removeCallbacks(hideAfterPause)
            context.registerReceiver(unplugged, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
            wakeLock.acquire()
        } else {
            main.postDelayed(hideAfterPause, PAUSED_TIME_MS)
            context.unregisterReceiver(unplugged)
            wakeLock.release()
        }
    }

    private fun show() {
        session.setMetadata(metadata())
        session.setPlaybackState(playbackState())
        session.isActive = true
        val service = service
        if (service != null) {
            service.show(notification())
        } else if (isPlaying && !isStarting) {
            try {
                context.startForegroundService(Intent(context, MusicService::class.java))
                isStarting = true
            } catch (_: IllegalStateException) {
                // Android refuses this to apps in the background, unless the user pressed a
                // media button. The music plays on for as long as Android lets it.
            }
        }
    }

    private fun hide() {
        main.removeCallbacks(hideAfterPause)
        session.isActive = false
        audio.abandonAudioFocusRequest(focus)
        hasFocus = false
        resumeAfterInterruption = false
        service?.run {
            stopForeground(android.app.Service.STOP_FOREGROUND_REMOVE)
            stopSelf()
        }
        service = null
    }

    // --- Other sound ---

    private var hasFocus = false
    private var resumeAfterInterruption = false

    /** Android lowers the volume by itself for short sounds, such as directions. */
    private val focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
        .setAudioAttributes(
            AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                .build(),
        )
        .setOnAudioFocusChangeListener(::onFocusChange, main)
        .build()

    private fun takeFocus(): Boolean {
        if (!hasFocus) {
            hasFocus = audio.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
        }
        return hasFocus
    }

    private fun onFocusChange(change: Int) {
        when (change) {
            AudioManager.AUDIOFOCUS_GAIN -> {
                hasFocus = true
                if (resumeAfterInterruption) press(PLAY)
            }
            AudioManager.AUDIOFOCUS_LOSS -> {
                hasFocus = false
                if (isPlaying) press(PAUSE)
            }
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> {
                hasFocus = false
                if (isPlaying) {
                    press(PAUSE)
                    resumeAfterInterruption = true
                }
            }
        }
    }

    private val unplugged = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) = press(PAUSE)
    }

    // --- What is shown ---

    private fun metadata(): MediaMetadata = MediaMetadata.Builder()
        .putString(MediaMetadata.METADATA_KEY_TITLE, now.title)
        .putString(MediaMetadata.METADATA_KEY_ARTIST, now.artist)
        .putString(MediaMetadata.METADATA_KEY_ALBUM, now.album)
        .putLong(MediaMetadata.METADATA_KEY_DURATION, now.durationMs ?: -1)
        .putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, picture)
        .build()

    private fun playbackState(): PlaybackState = PlaybackState.Builder()
        .setActions(
            PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or
                PlaybackState.ACTION_PLAY_PAUSE or PlaybackState.ACTION_STOP or
                PlaybackState.ACTION_SKIP_TO_NEXT or PlaybackState.ACTION_SKIP_TO_PREVIOUS or
                if (now.live) 0 else PlaybackState.ACTION_SEEK_TO,
        )
        .setState(
            if (isPlaying) PlaybackState.STATE_PLAYING else PlaybackState.STATE_PAUSED,
            now.positionMs,
            if (isPlaying) now.speed.toFloat() else 0f,
        )
        .build()

    private fun notification(): Notification = Notification.Builder(context, CHANNEL)
        .setSmallIcon(R.drawable.zofio_note)
        .setContentTitle(now.title)
        .setContentText(now.artist)
        .setLargeIcon(picture)
        .setContentIntent(openApp)
        .setVisibility(Notification.VISIBILITY_PUBLIC)
        .setOngoing(isPlaying)
        .addAction(button(R.drawable.zofio_previous, "Previous", PREVIOUS))
        .addAction(
            if (isPlaying) {
                button(R.drawable.zofio_pause, "Pause", PAUSE)
            } else {
                button(R.drawable.zofio_play, "Play", PLAY)
            },
        )
        .addAction(button(R.drawable.zofio_next, "Next", NEXT))
        .setStyle(
            Notification.MediaStyle()
                .setMediaSession(session.sessionToken)
                .setShowActionsInCompactView(0, 1, 2),
        )
        .build()

    private fun button(icon: Int, label: String, action: String): Notification.Action {
        val intent = Intent(context, MusicService::class.java).setAction(action)
        val press = PendingIntent.getService(context, 0, intent, PendingIntent.FLAG_IMMUTABLE)
        return Notification.Action.Builder(Icon.createWithResource(context, icon), label, press)
            .build()
    }

    private fun loadPicture(file: String?) {
        if (file == pictureFile) return
        pictureFile = file
        picture = null
        if (file == null) return
        pictureLoader.execute {
            val loaded = decode(file)
            main.post {
                // Unless another song has started in the meantime.
                if (file == pictureFile && now.status != NowPlaying.STOPPED) {
                    picture = loaded
                    show()
                }
            }
        }
    }

    /** Large covers would be too much for the notification. */
    private fun decode(file: String): Bitmap? {
        val options = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeFile(file, options)
        val size = minOf(options.outWidth, options.outHeight)
        options.inSampleSize = (size / PICTURE_SIZE).coerceAtLeast(1)
        options.inJustDecodeBounds = false
        return BitmapFactory.decodeFile(file, options)
    }

    companion object {
        const val PLAY = "play"
        const val PAUSE = "pause"
        const val NEXT = "next"
        const val PREVIOUS = "previous"
        const val STOP = "stop"
        const val CLOSE = "close"

        /** What the service and the plugin share. */
        var current: MediaControls? = null
    }
}
