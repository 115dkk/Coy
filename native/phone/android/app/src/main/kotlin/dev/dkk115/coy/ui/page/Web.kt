package dev.dkk115.coy.ui.page

import android.annotation.SuppressLint
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.net.Uri
import android.net.http.SslError
import android.webkit.HttpAuthHandler
import android.webkit.RenderProcessGoneDetail
import android.webkit.SslErrorHandler
import android.webkit.ValueCallback
import android.webkit.WebChromeClient
import android.webkit.WebResourceError
import android.webkit.WebResourceRequest
import android.webkit.WebResourceResponse
import android.webkit.WebView
import android.webkit.WebViewClient
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import androidx.webkit.ProxyConfig
import androidx.webkit.ProxyController
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import dev.dkk115.coy.core.PageWayInterface
import dev.dkk115.coy.model.PageTrouble
import dev.dkk115.coy.model.localPort

/** How the app asks for a file that a page wants: false when nothing on the phone gives one. */
internal typealias Choose = (Intent, answer: (Int, Intent?) -> Unit) -> Boolean

/**
 * A page of the computer in the system's own WebView, over [way]. Android knows one proxy for all WebViews of an app, so one of these is open at a time.
 */
@Stable
@SuppressLint("SetJavaScriptEnabled")
internal class Web(private val context: Context, private val way: PageWayInterface, kept: (WebView) -> Unit, private val choose: Choose) {
    var address by mutableStateOf("")
        private set
    var title by mutableStateOf<String?>(null)
        private set

    /** How much of it is there, from 0 to 1. */
    var loaded by mutableFloatStateOf(0f)
        private set
    var hasBefore by mutableStateOf(false)
        private set
    var trouble by mutableStateOf<PageTrouble?>(null)
        private set

    /** The page has offered a file, and there was no way to keep it. */
    var hasOffered by mutableStateOf(false)
        private set
    private var isOver = false
    private var isGone = false

    val view = WebView(context)

    init {
        // Before anything else is done with it.
        kept(view)
        view.settings.apply {
            javaScriptEnabled = true
            domStorageEnabled = true
            allowFileAccess = false
            allowContentAccess = false
            useWideViewPort = true
            loadWithOverviewMode = true
            builtInZoomControls = true
            displayZoomControls = false
        }
        view.webViewClient = Client()
        view.webChromeClient = Chrome()
        view.setDownloadListener { _, _, _, _, _ -> hasOffered = true }
    }

    /** What the computer serves to itself goes through the app, everything else straight to the network as in any browser. */
    fun open(address: String) {
        this.address = address
        // The rules are turned around: these go through the proxy, and only these. `removeImplicitRules` must not be among them. It counts as a rule as
        // well, and the last one that fits an address wins.
        val config = ProxyConfig.Builder().addProxyRule("127.0.0.1:${way.port()}").setReverseBypassEnabled(true)
        for (host in COMPUTER) config.addBypassRule(host)
        ProxyController.getInstance().setProxyOverride(config.build(), ContextCompat.getMainExecutor(context)) { if (!isOver) view.loadUrl(address) }
    }

    fun back() = view.goBack()

    fun reload() {
        trouble = null
        hasOffered = false
        view.reload()
    }

    /** The view has to be out of sight before. */
    fun end() {
        if (isOver) return
        isOver = true
        if (!isGone) view.stopLoading()
        view.destroy()
        ProxyController.getInstance().clearProxyOverride(ContextCompat.getMainExecutor(context)) {}
        way.end()
        (way as? AutoCloseable)?.close()
    }

    private inner class Client : WebViewClient() {
        override fun doUpdateVisitedHistory(view: WebView, url: String, isReload: Boolean) {
            address = url
            hasBefore = view.canGoBack()
        }

        override fun onPageStarted(view: WebView, url: String, favicon: Bitmap?) {
            address = url
            title = null
            hasOffered = false
        }

        override fun onPageFinished(view: WebView, url: String) {
            loaded = 1f
            hasBefore = view.canGoBack()
        }

        /** The proxy asks under a name that only the app knows. Whoever else asks is a page, and gets nothing. */
        override fun onReceivedHttpAuthRequest(view: WebView, handler: HttpAuthHandler, host: String?, realm: String?) =
            if (realm == way.realm() && handler.useHttpAuthUsernamePassword()) handler.proceed(way.user(), way.password()) else handler.cancel()

        /** The way to the computer is encrypted already, and a server for its own use has no certificate that anybody else knows. */
        @SuppressLint("WebViewClientOnReceivedSslError")
        override fun onReceivedSslError(view: WebView, handler: SslErrorHandler, error: SslError) =
            if (localPort(error.url) != null) handler.proceed() else handler.cancel()

        override fun onReceivedHttpError(view: WebView, request: WebResourceRequest, response: WebResourceResponse) {
            if (!request.isForMainFrame) return
            val why = response.responseHeaders?.entries?.find { it.key.equals("Coy-Page", ignoreCase = true) }?.value ?: return
            trouble = troubleOf(why)
        }

        /** The phone has taken the memory from the page. An app that does not take notice of it ends as well. */
        override fun onRenderProcessGone(view: WebView, detail: RenderProcessGoneDetail): Boolean {
            isGone = true
            trouble = PageTrouble.Failed
            return true
        }

        override fun onReceivedError(view: WebView, request: WebResourceRequest, error: WebResourceError) {
            if (request.isForMainFrame) trouble = PageTrouble.Failed
        }

        /** A page of the web opens here as well, since a sign-in leads there and back. What no browser shows goes to the app for it. */
        override fun shouldOverrideUrlLoading(view: WebView, request: WebResourceRequest): Boolean {
            val to = request.url
            if (to.scheme in BROWSED) return false
            if (to.scheme in HANDED_ON && request.hasGesture()) handOn(to)
            return true
        }
    }

    private fun handOn(to: Uri) = try {
        context.startActivity(Intent(Intent.ACTION_VIEW, to))
    } catch (_: ActivityNotFoundException) {
        // The phone has nothing for it.
    }

    private inner class Chrome : WebChromeClient() {
        override fun onProgressChanged(view: WebView, percent: Int) {
            loaded = percent / 100f
        }

        override fun onReceivedTitle(view: WebView, title: String?) {
            this@Web.title = title?.takeIf { it.isNotBlank() }
        }

        override fun onShowFileChooser(view: WebView, answer: ValueCallback<Array<Uri>>, wanted: FileChooserParams): Boolean {
            val can = choose(wanted.createIntent()) { code, data -> answer.onReceiveValue(FileChooserParams.parseResult(code, data)) }
            if (!can) answer.onReceiveValue(null)
            return true
        }
    }

    companion object {
        /** The names that a computer has for itself. */
        private val COMPUTER = listOf("localhost", "*.localhost", "127.0.0.1/8", "[::1]", "0.0.0.0")
        private val BROWSED = setOf("http", "https", "about", "blob", "data")
        private val HANDED_ON = setOf("mailto", "tel", "sms")

        /** Whether this phone has a WebView that can be told which way to take. A person can switch it off. */
        fun isAble(context: Context) = WebViewCompat.getCurrentWebViewPackage(context) != null &&
            listOf(WebViewFeature.PROXY_OVERRIDE, WebViewFeature.PROXY_OVERRIDE_REVERSE_BYPASS).all(WebViewFeature::isFeatureSupported)

        /** What the app's own proxy says in place of an answer. */
        fun troubleOf(why: String) = when (why) {
            "nobody" -> PageTrouble.Nobody
            "own" -> PageTrouble.Own
            "too-old" -> PageTrouble.OldComputer
            "unreachable" -> PageTrouble.Away
            else -> PageTrouble.Failed
        }
    }
}
