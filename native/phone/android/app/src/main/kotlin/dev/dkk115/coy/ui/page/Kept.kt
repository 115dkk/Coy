package dev.dkk115.coy.ui.page

import android.annotation.SuppressLint
import android.content.SharedPreferences
import android.webkit.CookieManager
import android.webkit.WebStorage
import android.webkit.WebView
import androidx.core.content.edit
import androidx.webkit.ProfileStore
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature

/**
 * What pages keep on the phone, for each computer by itself: `localhost:3000` is another page on every one. A WebView that has no profiles keeps what
 * belongs to one computer until a page of another one is opened.
 */
internal class Kept(private val notes: SharedPreferences) {
    /** Before the first thing that is done with the view. */
    @SuppressLint("RequiresFeature")
    fun lead(view: WebView, computer: String) {
        if (hasProfiles) {
            WebViewCompat.setProfile(view, computer)
        } else if (notes.getString(LAST, computer) != computer) {
            CookieManager.getInstance().removeAllCookies(null)
            WebStorage.getInstance().deleteAllData()
        }
        notes.edit {
            putString(LAST, computer)
            putStringSet(SEEN, notes.getStringSet(SEEN, emptySet()).orEmpty() + computer)
        }
    }

    /** The computer is removed. To ask for its profile starts the whole WebView, so that is done only where there was a page. */
    @SuppressLint("RequiresFeature")
    fun forget(computer: String) {
        val seen = notes.getStringSet(SEEN, emptySet()).orEmpty()
        if (computer !in seen) return
        notes.edit { putStringSet(SEEN, seen - computer) }
        if (!hasProfiles) return
        try {
            ProfileStore.getInstance().deleteProfile(computer)
        } catch (_: IllegalStateException) {
            // A page of it was open since the app started. What it kept goes at once, the empty profile stays.
            ProfileStore.getInstance().getProfile(computer)?.run {
                cookieManager.removeAllCookies(null)
                webStorage.deleteAllData()
            }
        }
    }

    private val hasProfiles get() = WebViewFeature.isFeatureSupported(WebViewFeature.MULTI_PROFILE)

    private companion object {
        const val LAST = "last"
        const val SEEN = "seen"
    }
}
