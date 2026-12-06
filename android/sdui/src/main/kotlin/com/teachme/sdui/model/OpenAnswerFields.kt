package com.teachme.sdui.model

import kotlinx.serialization.KSerializer
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.descriptors.SerialDescriptor
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.JsonDecoder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.contentOrNull

/** `open_answer.purpose` (sdui.md section 11.2). An unknown value is read as [Practice]: the block behaves as before. */
enum class OpenAnswerPurpose(
    val wire: String,
) {
    Practice("practice"),
    Diagnostic("diagnostic"),
    Assessment("assessment"),
    SurpriseCheck("surprise_check"),
    Integrated("integrated"),
}

/** `open_answer.difficulty`, meaningful with `purpose = diagnostic` only. An unknown value is read as absent. */
enum class OpenAnswerDifficulty(
    val wire: String,
) {
    Easy("easy"),
    Medium("medium"),
    Hard("hard"),
}

/** `open_answer.probe`. An unknown value is read as [Standard]. */
enum class OpenAnswerProbe(
    val wire: String,
) {
    Standard("standard"),
    EdgeCase("edge_case"),
    TeachBack("teach_back"),
}

/**
 * Decodes an enum by wire name and never fails on a value it does not know (a newer backend): the answer is
 * [fallback], which may be null. Decode only, like [BlockSerializer].
 */
private abstract class LenientEnumSerializer<T : Enum<T>>(
    name: String,
    private val values: List<T>,
    private val wire: (T) -> String,
    private val fallback: T?,
) : KSerializer<T?> {
    override val descriptor: SerialDescriptor = PrimitiveSerialDescriptor(name, PrimitiveKind.STRING)

    override fun deserialize(decoder: Decoder): T? {
        val text = (decoder as? JsonDecoder)?.decodeJsonElement()?.let { (it as? JsonPrimitive)?.contentOrNull }
        return values.firstOrNull { wire(it) == text } ?: fallback
    }

    override fun serialize(
        encoder: Encoder,
        value: T?,
    ) = encoder.encodeString(value?.let(wire).orEmpty())
}

internal object OpenAnswerPurposeSerializer : KSerializer<OpenAnswerPurpose> {
    private val delegate =
        object : LenientEnumSerializer<OpenAnswerPurpose>(
            "OpenAnswerPurpose",
            OpenAnswerPurpose.entries,
            { it.wire },
            OpenAnswerPurpose.Practice,
        ) {}
    override val descriptor: SerialDescriptor = delegate.descriptor

    override fun deserialize(decoder: Decoder): OpenAnswerPurpose =
        delegate.deserialize(decoder) ?: OpenAnswerPurpose.Practice

    override fun serialize(
        encoder: Encoder,
        value: OpenAnswerPurpose,
    ) = delegate.serialize(encoder, value)
}

internal object OpenAnswerProbeSerializer : KSerializer<OpenAnswerProbe> {
    private val delegate =
        object : LenientEnumSerializer<OpenAnswerProbe>(
            "OpenAnswerProbe",
            OpenAnswerProbe.entries,
            { it.wire },
            OpenAnswerProbe.Standard,
        ) {}
    override val descriptor: SerialDescriptor = delegate.descriptor

    override fun deserialize(decoder: Decoder): OpenAnswerProbe =
        delegate.deserialize(decoder) ?: OpenAnswerProbe.Standard

    override fun serialize(
        encoder: Encoder,
        value: OpenAnswerProbe,
    ) = delegate.serialize(encoder, value)
}

internal object OpenAnswerDifficultySerializer : KSerializer<OpenAnswerDifficulty?> {
    private val delegate =
        object : LenientEnumSerializer<OpenAnswerDifficulty>(
            "OpenAnswerDifficulty",
            OpenAnswerDifficulty.entries,
            { it.wire },
            null,
        ) {}
    override val descriptor: SerialDescriptor = delegate.descriptor

    override fun deserialize(decoder: Decoder): OpenAnswerDifficulty? = delegate.deserialize(decoder)

    override fun serialize(
        encoder: Encoder,
        value: OpenAnswerDifficulty?,
    ) = delegate.serialize(encoder, value)
}
