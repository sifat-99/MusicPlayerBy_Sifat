package com.sifat.dev.zofio

import android.graphics.Color
import android.os.Bundle
import android.webkit.WebView
import androidx.activity.SystemBarStyle
import androidx.activity.enableEdgeToEdge

/** The first WebView that tells the page how much the status and navigation bars cover. */
private const val FIRST_WEBVIEW_WITH_INSETS = 136

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    // The app is always dark, so the icons in the bars must be light.
    val bars = SystemBarStyle.dark(Color.TRANSPARENT)
    val webView = WebView.getCurrentWebViewPackage()?.versionName
    val version = webView?.substringBefore('.')?.toIntOrNull() ?: 0
    if (version >= FIRST_WEBVIEW_WITH_INSETS) {
      enableEdgeToEdge(bars, bars)
    }
    super.onCreate(savedInstanceState)
  }
}
