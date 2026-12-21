package org.flowie.rune

import android.app.Application
import java.security.KeyStore
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.X509TrustManager

/** Let the Rust client query this app's active system trust anchors when sync starts. */
class FlowieApplication : Application() {
    override fun onCreate() {
        super.onCreate()
        System.loadLibrary("flowie_rune")
        bindSystemTrust()
    }

    private external fun bindSystemTrust()

    @Suppress("unused") // Called through JNI only after explicit sync consent.
    private fun syncSystemRoots(): Array<ByteArray> {
        val factory = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm())
        factory.init(null as KeyStore?)
        val manager = factory.trustManagers.filterIsInstance<X509TrustManager>().single()
        return manager.acceptedIssuers.map { it.encoded }.toTypedArray()
    }
}
