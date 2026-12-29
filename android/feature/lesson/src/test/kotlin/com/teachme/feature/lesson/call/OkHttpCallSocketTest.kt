package com.teachme.feature.lesson.call

import mockwebserver3.MockResponse
import mockwebserver3.MockWebServer
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Test
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

class OkHttpCallSocketTest {
    private val seen = LinkedBlockingQueue<Any>()

    private val listener =
        object : CallSocketListener {
            override fun onOpen() {
                seen.put("open")
            }

            override fun onText(text: String) {
                seen.put("text:$text")
            }

            override fun onBinary(bytes: ByteArray) {
                seen.put(bytes)
            }

            override fun onClosed(httpStatus: Int?) {
                seen.put("closed:$httpStatus")
            }
        }

    private fun next(): Any = checkNotNull(seen.poll(5, TimeUnit.SECONDS))

    @Test
    fun sendsTheBearerTokenAndCarriesBothFrameKinds() {
        MockWebServer().use { server ->
            server.enqueue(
                MockResponse
                    .Builder()
                    .webSocketUpgrade(
                        object : WebSocketListener() {
                            override fun onMessage(
                                webSocket: WebSocket,
                                text: String,
                            ) {
                                webSocket.send(text)
                            }

                            override fun onMessage(
                                webSocket: WebSocket,
                                bytes: ByteString,
                            ) {
                                webSocket.send(bytes)
                                webSocket.close(1000, null)
                            }
                        },
                    ).build(),
            )
            server.start()
            val url = checkNotNull(callSocketUrl(server.url("/").toString(), "c1"))
            val socket = OkHttpCallSocketFactory().open(url, "tok", listener)

            assertEquals("open", next())
            socket.sendText("hi")
            assertEquals("text:hi", next())
            socket.sendBinary(byteArrayOf(1, 2))
            assertArrayEquals(byteArrayOf(1, 2), next() as ByteArray)
            assertEquals("closed:null", next())

            val request = server.takeRequest()
            assertEquals("/api/v1/calls/c1/ws", request.url.encodedPath)
            assertEquals("Bearer tok", request.headers["Authorization"])
        }
    }

    @Test
    fun closingBeforeTheUpgradeAbandonsIt() {
        MockWebServer().use { server ->
            server.enqueue(
                MockResponse
                    .Builder()
                    .webSocketUpgrade(object : WebSocketListener() {})
                    .headersDelay(1, TimeUnit.SECONDS)
                    .build(),
            )
            server.start()
            val url = checkNotNull(callSocketUrl(server.url("/").toString(), "c1"))
            OkHttpCallSocketFactory().open(url, "tok", listener).close()

            assertEquals("closed:null", next())
        }
    }

    @Test
    fun aRefusedUpgradeReportsItsStatus() {
        MockWebServer().use { server ->
            server.enqueue(MockResponse.Builder().code(409).build())
            server.start()
            val url = checkNotNull(callSocketUrl(server.url("/").toString(), "c1"))
            OkHttpCallSocketFactory().open(url, "tok", listener)

            assertEquals("closed:409", next())
        }
    }
}
