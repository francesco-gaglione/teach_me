package com.teachme.core.model

/** The haptic cues of dictation (dictation.md sections 3 and 5). Nothing is ever spoken or played while recording. */
enum class DictationHaptic {
    /** Recording started, or was stopped by the learner. */
    Tick,

    /** One minute fifteen seconds to the limit (1:45), or the recording stopped by itself at 2:00. */
    DoubleTick,

    /** The dictated text was inserted. */
    Confirm,
}

/**
 * The cue for the change of the dictation state from [previous] to [next], as felt by the field [fieldId]; null when
 * there is none. Pure: the field plays it with the system haptics (which respect the user's haptic setting).
 */
fun dictationHapticFor(
    previous: DictationState,
    next: DictationState,
    fieldId: String,
): DictationHaptic? {
    val before = previous as? DictationState.Recording
    return when {
        next is DictationState.Recording && next.fieldId == fieldId ->
            when {
                before?.fieldId != fieldId -> DictationHaptic.Tick
                before.remainingSeconds == null && next.remainingSeconds != null -> DictationHaptic.DoubleTick
                else -> null
            }
        before?.fieldId == fieldId && next is DictationState.Transcribing && next.fieldId == fieldId ->
            if (next.reachedLimit) DictationHaptic.DoubleTick else DictationHaptic.Tick
        // Stopped without reaching the server: too short (error), cancelled or dropped (idle).
        before?.fieldId == fieldId -> DictationHaptic.Tick
        else -> null
    }
}
