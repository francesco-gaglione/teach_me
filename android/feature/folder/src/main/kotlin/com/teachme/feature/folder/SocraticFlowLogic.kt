package com.teachme.feature.folder

import com.teachme.core.model.NextStep
import com.teachme.core.model.TopicState
import com.teachme.core.model.TutoringMode
import com.teachme.feature.lesson.ProgressSection
import com.teachme.feature.lesson.SkillMapEffect
import com.teachme.feature.lesson.opensMethodSheet
import com.teachme.feature.mission.TopicTab

/**
 * The next step is read whatever tab is open, as soon as the Topic is ready and socratic: the `GET` queues the skill
 * decomposition (skills.md section 10), so a learner who stays in the chat after the research must still trigger it
 * (socratic-flow.md 2 and 3.3).
 */
internal fun isNextStepRead(
    topicState: TopicState,
    mode: TutoringMode?,
): Boolean = topicState == TopicState.Ready && mode == TutoringMode.Socratic

/**
 * Whether the toast "Le abilità sono pronte da confermare." is skipped (socratic-flow.md T3): the learner is on Lezioni
 * (the card is there), on the map, or in the chat with the pointer in view. Fonti and Mission show neither: toast.
 */
internal fun suppressProposalToast(
    tab: TopicTab,
    progressSection: ProgressSection,
    pathStepInView: Boolean,
): Boolean =
    when (tab) {
        TopicTab.Lessons -> true
        TopicTab.Progress -> progressSection == ProgressSection.Map
        TopicTab.Chat -> pathStepInView
        TopicTab.Resources, TopicTab.Mission -> false
    }

/**
 * Trigger 3 of the method sheet, the fallback (socratic-flow.md 5): the learner is on Lessons of a ready socratic Topic and
 * the card drawn is a real step (not "Sto scomponendo…", not "Conferma le abilità…"). It never fires while another sheet
 * ([blocked]: the settings page or the sheet itself) is open; the screen asks again when that clears.
 */
internal fun methodSheetFallbackDue(
    tab: TopicTab,
    socraticReady: Boolean,
    step: NextStep?,
    blocked: Boolean,
): Boolean = tab == TopicTab.Lessons && socraticReady && !blocked && step?.opensMethodSheet() == true

/**
 * Whether the method sheet may open right now (socratic-flow.md 5): the learner is on Lezioni and neither the settings page
 * nor the sheet is open. When it is not, the intent is parked (the flag is already claimed) until this holds again, so that
 * "Ho capito" never drags a learner who changed tab to Lezioni.
 */
internal fun methodIntroCanOpen(
    tab: TopicTab,
    settingsOpen: Boolean,
    introOpen: Boolean,
): Boolean = tab == TopicTab.Lessons && !settingsOpen && !introOpen

/** The `branch_key` of the single branch of a flat map (skills.md section 3). */
private const val FLAT_BRANCH_KEY = "main"

/**
 * Whether the method sheet uses its flat wording. Known as soon as the skill map is read, the next-step card resolved it,
 * or the step itself is about the key of a flat map: the text never flips under the reader.
 */
internal fun methodSheetFlat(
    mapIsFlat: Boolean,
    resolvedFlat: Boolean,
    step: NextStep?,
): Boolean = mapIsFlat || resolvedFlat || step?.branchKey == FLAT_BRANCH_KEY

/** The learner is looking at the map (Progress tab, map section): the only place where the automatic landing is understood. */
internal fun isOnMap(
    tab: TopicTab,
    progressSection: ProgressSection,
): Boolean = tab == TopicTab.Progress && progressSection == ProgressSection.Map

/** The toast that follows the confirmation of the skills; every one is shown by the Topic screen with these texts. */
internal enum class ConfirmToast {
    /** "Abilità confermate." with no action: the switch already happened. */
    Confirmed,

    /** "Abilità confermate." with "Vai al prossimo passo": the learner is not where the switch would be understood. */
    ConfirmedGoNext,

    /** "Le abilità sono già confermate." with "Vai al prossimo passo" (409: another device confirmed). */
    AlreadyConfirmedGoNext,
}

internal data class ConfirmLanding(
    val switchToLessons: Boolean,
    val toast: ConfirmToast?,
)

/**
 * What the Topic screen does after the skills were confirmed (socratic-flow.md T4, section 4). The only automatic switch of
 * the flow happens when the map was still on screen on the `200`; a `409` already-confirmed never switches. When the
 * method sheet is going to open over Lezioni ([methodSheetWillOpen]) the plain toast is skipped. [stillOnMap] is read again
 * right before the switch (a suspend read sits in between): a learner who left the map meanwhile is not moved.
 */
internal fun confirmLanding(
    effect: SkillMapEffect,
    methodSheetWillOpen: Boolean,
    stillOnMap: Boolean = (effect as? SkillMapEffect.Confirmed)?.stillOnMap == true,
): ConfirmLanding? =
    when (effect) {
        is SkillMapEffect.Confirmed ->
            if (stillOnMap) {
                ConfirmLanding(true, ConfirmToast.Confirmed.takeUnless { methodSheetWillOpen })
            } else {
                ConfirmLanding(false, ConfirmToast.ConfirmedGoNext)
            }
        SkillMapEffect.AlreadyConfirmed -> ConfirmLanding(false, ConfirmToast.AlreadyConfirmedGoNext)
        SkillMapEffect.ProposalChanged -> null
    }
