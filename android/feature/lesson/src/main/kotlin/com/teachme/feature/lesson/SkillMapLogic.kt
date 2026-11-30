package com.teachme.feature.lesson

import com.teachme.core.model.BranchStatus
import com.teachme.core.model.Skill
import com.teachme.core.model.SkillBranch
import com.teachme.core.model.SkillMap
import com.teachme.core.model.SkillMapStatus
import com.teachme.core.model.TutoringMode
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.ZonedDateTime

/** How a skill row talks about the level (skill-map.md section 4.2). */
enum class SkillLevelDisplay {
    /** Level 0, not estimated, branch not yet diagnosed: "Da valutare con la diagnosi", an empty meter. */
    NotPlaced,

    /** "Circa livello N" plus the estimate line. */
    Estimated,
    Measured,
}

internal fun skillLevelDisplay(
    skill: Skill,
    branch: SkillBranch,
): SkillLevelDisplay =
    when {
        skill.estimated -> SkillLevelDisplay.Estimated
        skill.level == 0 &&
            (branch.status == BranchStatus.NotStarted || branch.status == BranchStatus.Diagnosing) ->
            SkillLevelDisplay.NotPlaced
        else -> SkillLevelDisplay.Measured
    }

/** "Da rinforzare": the weakest skill, only when it is really below the target (skill-map.md section 5.3). */
internal fun SkillBranch.skillToReinforce(): Skill? = weakestSkill?.takeIf { it.belowTarget }

/** A skill that went down: the peak was higher than the level now (a neutral "un tempo eri al livello N"). */
internal fun Skill.hasPeakAboveLevel(): Boolean = peakLevel > level

/**
 * Branches open at first (skill-map.md section 5.3). Proposed: the first one. Socratic: the first branch not passed (the next
 * step is not read in this stage, so it is the fallback the design gives). Standard: the first with a skill below target.
 * Never more than one.
 */
internal fun initialOpenBranches(map: SkillMap): Set<String> {
    val first = map.branches.firstOrNull() ?: return emptySet()
    val key =
        when {
            map.status == SkillMapStatus.Proposed -> first.key
            map.tutoringMode == TutoringMode.Socratic ->
                (map.branches.firstOrNull { it.status != BranchStatus.Passed } ?: first).key
            else -> (map.branches.firstOrNull { b -> b.activeSkills.any { it.belowTarget } } ?: first).key
        }
    return setOf(key)
}

/** Which day [at] falls on, for "oggi alle 18:30" / "domani alle 09:00" / "il 3 dicembre alle 09:00" (section 6.1). */
enum class AvailableDay { Today, Tomorrow, Other }

internal fun availableDay(
    at: Instant,
    now: Instant,
    zone: ZoneId,
): AvailableDay {
    val today = LocalDate.ofInstant(now, zone)
    return when (ZonedDateTime.ofInstant(at, zone).toLocalDate()) {
        today -> AvailableDay.Today
        today.plusDays(1) -> AvailableDay.Tomorrow
        else -> AvailableDay.Other
    }
}
