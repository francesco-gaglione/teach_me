package com.teachme.feature.lesson

import com.teachme.core.model.BranchStatus
import com.teachme.core.model.SkillMapStatus
import com.teachme.core.model.TutoringMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import java.time.Instant
import java.time.ZoneOffset

class SkillMapLogicTest {
    private val branch = sampleBranch("a", "A", 0, BranchStatus.NotStarted, emptyList())

    @Test
    fun `level 0 before the diagnosis is not placed, but an estimate or a diagnosed branch is measured`() {
        val zero = sampleSkill("s")
        assertEquals(SkillLevelDisplay.NotPlaced, skillLevelDisplay(zero, branch))
        assertEquals(
            SkillLevelDisplay.NotPlaced,
            skillLevelDisplay(zero, branch.copy(status = BranchStatus.Diagnosing)),
        )
        assertEquals(SkillLevelDisplay.Measured, skillLevelDisplay(zero, branch.copy(status = BranchStatus.Learning)))
        assertEquals(
            SkillLevelDisplay.Estimated,
            skillLevelDisplay(sampleSkill("s", estimated = true, level = 2), branch),
        )
        assertEquals(SkillLevelDisplay.Measured, skillLevelDisplay(sampleSkill("s", level = 1), branch))
    }

    @Test
    fun `the skill to reinforce is the weakest one and only while it is below the target`() {
        val weak = sampleSkill("w", level = 1)
        val ok = sampleSkill("o", level = 4, position = 1)
        assertEquals(
            "w",
            sampleBranch("a", "A", 0, BranchStatus.Learning, listOf(weak, ok), weakest = "w").skillToReinforce()?.key,
        )
        assertNull(sampleBranch("a", "A", 0, BranchStatus.Passed, listOf(ok), weakest = "o").skillToReinforce())
        assertNull(sampleBranch("a", "A", 0, BranchStatus.Learning, listOf(ok), weakest = null).skillToReinforce())
    }

    @Test
    fun `the first branch to open follows the mode and the status of the map`() {
        val tree = sampleTreeMap()
        assertEquals(setOf("fundamentals"), initialOpenBranches(tree))
        val passedFirst =
            tree.copy(
                branches =
                    tree.branches.mapIndexed { i, b ->
                        if (i ==
                            0
                        ) {
                            b.copy(status = BranchStatus.Passed)
                        } else {
                            b
                        }
                    },
            )
        assertEquals(setOf("types"), initialOpenBranches(passedFirst))
        val standard = passedFirst.copy(tutoringMode = TutoringMode.Standard)
        // Standard: the first branch with a skill below target, whatever its status.
        assertEquals(setOf("fundamentals"), initialOpenBranches(standard))
        assertEquals(setOf("fundamentals"), initialOpenBranches(passedFirst.copy(status = SkillMapStatus.Proposed)))
    }

    @Test
    fun `derived values come from the served fields`() {
        val map = sampleTreeMap()
        assertEquals(5, map.activeSkillCount)
        assertEquals(false, map.allAtTarget)
        assertEquals(true, sampleFlatMap().hasEstimates)
        assertEquals(true, sampleSkill("p", level = 2, peak = 3).hasPeakAboveLevel())
        assertEquals(false, sampleSkill("p", level = 3, peak = 3).hasPeakAboveLevel())
    }

    @Test
    fun `an availability instant is told apart as today, tomorrow or another day in the local zone`() {
        val zone = ZoneOffset.ofHours(1)
        val now = Instant.parse("2026-12-01T10:00:00Z")
        assertEquals(AvailableDay.Today, availableDay(Instant.parse("2026-12-01T18:30:00Z"), now, zone))
        // 23:30 UTC is already the 2nd for a person at UTC+1.
        assertEquals(AvailableDay.Tomorrow, availableDay(Instant.parse("2026-12-01T23:30:00Z"), now, zone))
        assertEquals(AvailableDay.Other, availableDay(Instant.parse("2026-12-03T09:00:00Z"), now, zone))
    }
}
