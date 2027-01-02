package com.sifat.dev.zofio.mobile

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.database.ContentObserver
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.MediaStore
import android.provider.Settings
import androidx.activity.result.ActivityResult
import androidx.activity.result.IntentSenderRequest
import androidx.appcompat.app.AppCompatActivity
import app.tauri.PermissionState
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import com.google.android.gms.auth.api.identity.AuthorizationRequest
import com.google.android.gms.auth.api.identity.ClearTokenRequest
import com.google.android.gms.auth.api.identity.Identity
import com.google.android.gms.common.api.ApiException
import com.google.android.gms.common.api.CommonStatusCodes
import com.google.android.gms.common.api.Scope
import kotlin.concurrent.thread

@InvokeArg
internal class ListenArgs {
    lateinit var handler: Channel
}

/** The same as `NowPlaying` in `lib.rs`. */
@InvokeArg
internal class NowPlaying {
    var status: String = STOPPED
    var title: String = ""
    var artist: String? = null
    var album: String? = null
    var artwork: String? = null
    var positionMs: Long = 0
    var durationMs: Long? = null
    var speed: Double = 1.0
    var live: Boolean = false

    companion object {
        const val STOPPED = "stopped"
        const val PLAYING = "playing"
    }
}

@InvokeArg
internal class GoogleAccessArgs {
    lateinit var permission: String
    var asks: Boolean = false
}

@InvokeArg
internal class ForgetGoogleAccessArgs {
    lateinit var access: String
}

private const val AUDIO = "audio"
private const val STORAGE = "storage"

/** An answer that comes faster than this was not given by a person. */
private const val QUICKEST_ANSWER_MS = 400

/** Copying an album causes many changes, which are reported together after this time. */
private const val SETTLING_TIME_MS = 3000L

/** Receives the requests from `lib.rs`. All of them arrive on the main thread. */
@TauriPlugin(
    permissions = [
        Permission(strings = [Manifest.permission.READ_MEDIA_AUDIO], alias = AUDIO),
        Permission(strings = [Manifest.permission.READ_EXTERNAL_STORAGE], alias = STORAGE),
    ],
)
class MobilePlugin(private val activity: Activity) : Plugin(activity) {
    private val permission = if (Build.VERSION.SDK_INT >= 33) AUDIO else STORAGE
    private var handler: Channel? = null
    private var askedAt = 0L

    private val main = Handler(Looper.getMainLooper())
    private val reportChange = Runnable { send("songs_changed") }
    private val songObserver = object : ContentObserver(main) {
        override fun onChange(selfChange: Boolean) {
            main.removeCallbacks(reportChange)
            main.postDelayed(reportChange, SETTLING_TIME_MS)
        }
    }

    @Command
    fun listen(invoke: Invoke) {
        handler = invoke.parseArgs(ListenArgs::class.java).handler
        MediaControls.current?.close()
        MediaControls.current = MediaControls(activity.applicationContext, ::send)
        activity.contentResolver.registerContentObserver(
            MediaStore.Audio.Media.EXTERNAL_CONTENT_URI,
            true,
            songObserver,
        )
        invoke.resolve()
    }

    @Command
    fun update(invoke: Invoke) {
        MediaControls.current?.update(invoke.parseArgs(NowPlaying::class.java))
        invoke.resolve()
    }

    @Command
    fun songs(invoke: Invoke) {
        if (!canSeeSongs()) {
            invoke.resolve(JSObject())
            return
        }
        thread {
            try {
                val files = JSArray()
                findSongs().forEach { files.put(it) }
                invoke.resolve(JSObject().apply { put("files", files) })
            } catch (error: Exception) {
                invoke.reject("The phone's songs could not be listed: ${error.message}")
            }
        }
    }

    @Command
    fun askForSongs(invoke: Invoke) {
        if (canSeeSongs()) {
            invoke.resolve()
        } else {
            askedAt = SystemClock.elapsedRealtime()
            requestPermissionForAlias(permission, invoke, "answered")
        }
    }

    @PermissionCallback
    fun answered(invoke: Invoke) {
        // After two refusals Android refuses by itself, without asking. Then only the
        // system's settings can change it.
        val wasAsked = SystemClock.elapsedRealtime() - askedAt > QUICKEST_ANSWER_MS
        if (!canSeeSongs() && !wasAsked) {
            val app = Uri.fromParts("package", activity.packageName, null)
            activity.startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, app))
        }
        invoke.resolve()
    }

    @Command
    fun leave(invoke: Invoke) {
        activity.moveTaskToBack(true)
        invoke.resolve()
    }

    // --- Google ---

    private val google by lazy { Identity.getAuthorizationClient(activity) }

    @Command
    fun googleAccess(invoke: Invoke) {
        val args = invoke.parseArgs(GoogleAccessArgs::class.java)
        val request = AuthorizationRequest.builder()
            .setRequestedScopes(listOf(Scope(args.permission)))
            .build()
        google.authorize(request)
            .addOnSuccessListener { result ->
                val question = result.pendingIntent
                when {
                    !result.hasResolution() -> invoke.answer(result.accessToken)
                    args.asks && question != null -> {
                        val sender = IntentSenderRequest.Builder(question.intentSender).build()
                        startIntentSenderForResult(invoke, sender, "googleAnswered")
                    }
                    else -> invoke.answer(null)
                }
            }
            .addOnFailureListener { invoke.reject(explain(it)) }
    }

    @ActivityCallback
    fun googleAnswered(invoke: Invoke, result: ActivityResult) {
        try {
            val answer = google.getAuthorizationResultFromIntent(result.data)
            invoke.answer(answer.accessToken)
        } catch (error: ApiException) {
            invoke.reject(explain(error))
        }
    }

    @Command
    fun forgetGoogleAccess(invoke: Invoke) {
        val access = invoke.parseArgs(ForgetGoogleAccessArgs::class.java).access
        google.clearToken(ClearTokenRequest.builder().setToken(access).build())
            .addOnSuccessListener { invoke.resolve() }
            .addOnFailureListener { invoke.reject(explain(it)) }
    }

    private fun Invoke.answer(access: String?) {
        val data = JSObject()
        access?.let { data.put("access", it) }
        resolve(data)
    }

    private fun explain(error: Exception): String =
        when ((error as? ApiException)?.statusCode) {
            CommonStatusCodes.CANCELED -> "The login was cancelled."
            CommonStatusCodes.NETWORK_ERROR ->
                "Google cannot be reached. Check your internet connection."
            CommonStatusCodes.DEVELOPER_ERROR ->
                "Google does not know this app yet. Add an Android client to your Google project."
            CommonStatusCodes.API_NOT_CONNECTED ->
                "This phone has no Google services, so you cannot log in."
            else -> "Google refused this: ${error.message}"
        }

    override fun onResume(activity: AppCompatActivity) = send("shown")

    override fun onStop(activity: AppCompatActivity) = send("hidden")

    override fun onDestroy(activity: AppCompatActivity) {
        activity.contentResolver.unregisterContentObserver(songObserver)
        main.removeCallbacks(reportChange)
    }

    private fun send(event: String, positionMs: Long? = null) {
        val data = JSObject()
        data.put("event", event)
        positionMs?.let { data.put("positionMs", it) }
        handler?.send(data)
    }

    private fun canSeeSongs() = getPermissionState(permission) == PermissionState.GRANTED

    /** Everything that Android considers music, so no ringtones or voice messages. */
    private fun findSongs(): List<String> {
        val music = if (Build.VERSION.SDK_INT >= 29) {
            MediaStore.Audio.Media.getContentUri(MediaStore.VOLUME_EXTERNAL)
        } else {
            MediaStore.Audio.Media.EXTERNAL_CONTENT_URI
        }
        @Suppress("DEPRECATION") // Still the way to open files outside Android's own APIs.
        val path = MediaStore.Audio.Media.DATA
        val songs = mutableListOf<String>()
        activity.contentResolver
            .query(music, arrayOf(path), "${MediaStore.Audio.Media.IS_MUSIC} != 0", null, null)
            ?.use { rows ->
                while (rows.moveToNext()) {
                    rows.getString(0)?.let(songs::add)
                }
            }
        return songs
    }
}
