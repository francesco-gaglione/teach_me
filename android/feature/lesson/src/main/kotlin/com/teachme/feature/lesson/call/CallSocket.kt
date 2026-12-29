package com.teachme.feature.lesson.call

import okhttp3.HttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import okio.ByteString.Companion.toByteString
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

private const val CONNECT_TIMEOUT_SECONDS = 10L

/** A dropped network is noticed by a missing pong within this time. */
private const val PING_SECONDS = 15L
private const val NORMAL_CLOSURE = 1000

/** The WebSocket of a call, as [CallConnection] needs it. */
interface CallSocket {
    fun sendText(text: String)

    fun sendBinary(bytes: ByteArray)

    /** Closes the socket; before it has opened, abandons the upgrade. */
    fun close()
}

/** What happens on a [CallSocket]; the methods may be called from any thread. */
interface CallSocketListener {
    fun onOpen()

    fun onText(text: String)

    fun onBinary(bytes: ByteArray)

    /** The socket is gone, or never opened. [httpStatus] is set when the upgrade was refused (404, 409, 401). */
    fun onClosed(httpStatus: Int? = null)
}

fun interface CallSocketFactory {
    fun open(
        url: HttpUrl,
        token: String,
        listener: CallSocketListener,
    ): CallSocket
}

/** [CallSocketFactory] on OkHttp. Redirects are not followed: the token must not leave the configured host. */
class OkHttpCallSocketFactory(
    private val client: OkHttpClient =
        OkHttpClient
            .Builder()
            .connectTimeout(CONNECT_TIMEOUT_SECONDS, TimeUnit.SECONDS)
            .pingInterval(PING_SECONDS, TimeUnit.SECONDS)
            .followRedirects(false)
            .followSslRedirects(false)
            .build(),
    /** Sent as `X-App-Version`, like on every other request. */
    private val appVersion: String? = null,
) : CallSocketFactory {
    override fun open(
        url: HttpUrl,
        token: String,
        listener: CallSocketListener,
    ): CallSocket {
        val request =
            Request
                .Builder()
                .url(url)
                .header("Authorization", "Bearer ${token.trim()}")
                .apply { appVersion?.let { header("X-App-Version", it) } }
                .build()
        val opened = AtomicBoolean()
        val socket = client.newWebSocket(request, adapter(listener, opened))
        return object : CallSocket {
            override fun sendText(text: String) {
                socket.send(text)
            }

            override fun sendBinary(bytes: ByteArray) {
                socket.send(bytes.toByteString())
            }

            override fun close() {
                // close() alone would let a pending upgrade complete.
                if (opened.get()) socket.close(NORMAL_CLOSURE, null) else socket.cancel()
            }
        }
    }

    private fun adapter(
        listener: CallSocketListener,
        opened: AtomicBoolean,
    ) = object : WebSocketListener() {
        override fun onOpen(
            webSocket: WebSocket,
            response: Response,
        ) {
            opened.set(true)
            listener.onOpen()
        }

        override fun onMessage(
            webSocket: WebSocket,
            text: String,
        ) = listener.onText(text)

        override fun onMessage(
            webSocket: WebSocket,
            bytes: ByteString,
        ) = listener.onBinary(bytes.toByteArray())

        override fun onClosing(
            webSocket: WebSocket,
            code: Int,
            reason: String,
        ) {
            webSocket.close(NORMAL_CLOSURE, null)
            listener.onClosed()
        }

        override fun onFailure(
            webSocket: WebSocket,
            t: Throwable,
            response: Response?,
        ) = listener.onClosed(response?.code?.takeIf { it != SWITCHING_PROTOCOLS })
    }

    private companion object {
        const val SWITCHING_PROTOCOLS = 101
    }
}
