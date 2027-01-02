package com.sifat.dev.zofio.mobile

import android.app.Service
import android.content.Intent
import android.os.IBinder

/** Tells Android that music is playing, so that it lets the app run in the background. */
class MusicService : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val controls = MediaControls.current
        if (controls == null) {
            stopSelf()
        } else {
            controls.attach(this)
            intent?.action?.let(controls::press)
        }
        // There is nothing to go on with after the app has been closed.
        return START_NOT_STICKY
    }

    /** The user swiped the app away. */
    override fun onTaskRemoved(rootIntent: Intent?) {
        MediaControls.current?.press(MediaControls.CLOSE)
        MediaControls.current?.close()
        stopSelf()
    }

    override fun onDestroy() {
        MediaControls.current?.detach(this)
    }
}
