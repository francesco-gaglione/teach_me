package com.teachme.feature.lesson

import com.teachme.core.model.BranchStatus
import com.teachme.core.model.SkillBranch
import com.teachme.core.model.SkillStatus
import org.junit.Assert.assertEquals
import org.junit.Test

class AssessmentPathTest {
    private val tree = sampleTreeMap()

    /** "fundamentals" is passed: "types" is the only open branch, so it is the last. */
    private val fundamentalsPassed =
        tree.copy(branches = tree.branches.map { it.withStatus("fundamentals", BranchStatus.Passed) })

    @Test
    fun `a branch that is not the last is variant A with its own name`() {
        val path = diagnosticPath(tree, "fundamentals")
        assertEquals(DiagnosticPath(PathVariant.NextBranch, "Fondamenti del linguaggio"), path)
        assertEquals(
            listOf(PathStage.Diagnostic, PathStage.Lessons, PathStage.BranchCheck, PathStage.NextBranch),
            path.stages,
        )
    }

    @Test
    fun `the last branch is variant B and ends with the final check`() {
        val path = diagnosticPath(fundamentalsPassed, "types")
        assertEquals(DiagnosticPath(PathVariant.LastBranch, "Tipi e tratti"), path)
        assertEquals(
            listOf(PathStage.Diagnostic, PathStage.Lessons, PathStage.BranchCheck, PathStage.FinalCheck),
            path.stages,
        )
    }

    @Test
    fun `a flat map is variant C, never D`() {
        val path = diagnosticPath(sampleFlatMap(), null)
        assertEquals(PathVariant.Flat, path.variant)
        assertEquals(listOf(PathStage.Diagnostic, PathStage.Lessons, PathStage.FinalCheck), path.stages)
    }

    @Test
    fun `no map, or a branch the map does not know, is variant D with the short strip`() {
        assertEquals(PathVariant.Unknown, diagnosticPath(null, "types").variant)
        assertEquals(PathVariant.Unknown, diagnosticPath(tree, "gone").variant)
        assertEquals(PathVariant.Unknown, diagnosticPath(tree, null).variant)
        assertEquals(
            listOf(PathStage.Diagnostic, PathStage.Lessons, PathStage.BranchCheck),
            diagnosticPath(null, null).stages,
        )
    }

    @Test
    fun `a lesson is of a branched map when its branch key is set and is not the key of a flat map`() {
        assertEquals(true, isBranchedKey("fundamentals"))
        assertEquals(false, isBranchedKey(null))
        assertEquals(false, isBranchedKey("main"))
    }

    @Test
    fun `the strip says the diagnosis is done, the lessons are now and the rest later`() {
        assertEquals(
            listOf(StageState.Done, StageState.Now, StageState.Later, StageState.Later),
            diagnosticPath(tree, "fundamentals").stages.states(),
        )
    }

    @Test
    fun `a branch that is followed only by passed branches counts as the last`() {
        val passedLast = tree.copy(branches = tree.branches.map { it.withStatus("types", BranchStatus.Passed) })
        assertEquals(PathVariant.LastBranch, diagnosticPath(passedLast, "fundamentals").variant)
        assertEquals(PassedNext.FinalCheck, passedNext(passedLast, "fundamentals"))
    }

    @Test
    fun `a passed branch names the next one, or the final check, or nothing when unknown`() {
        assertEquals(PassedNext.Branch("Tipi e tratti"), passedNext(tree, "fundamentals"))
        assertEquals(PassedNext.FinalCheck, passedNext(fundamentalsPassed, "types"))
        assertEquals(PassedNext.FinalCheck, passedNext(sampleFlatMap(), "main"))
        assertEquals(PassedNext.Unknown, passedNext(null, "types"))
        assertEquals(PassedNext.Unknown, passedNext(tree, "gone"))
    }

    @Test
    fun `an earlier branch that is still open is the next one, as the backend picks it`() {
        // "types" (position 1) is the current one; "fundamentals" (position 0) is still learning: it comes next.
        assertEquals(PathVariant.NextBranch, diagnosticPath(tree, "types").variant)
        assertEquals(PassedNext.Branch("Fondamenti del linguaggio"), passedNext(tree, "types"))
    }

    @Test
    fun `a later branch that is already passed does not count as next`() {
        val laterPassed = tree.copy(branches = tree.branches.map { it.withStatus("types", BranchStatus.Passed) })
        assertEquals(PathVariant.LastBranch, diagnosticPath(laterPassed, "fundamentals").variant)
        assertEquals(PassedNext.FinalCheck, passedNext(laterPassed, "fundamentals"))
    }

    @Test
    fun `the first open branch by position wins, whatever the input order`() {
        val three =
            sampleMap(
                listOf(
                    sampleBranch("c", "C", 2, BranchStatus.NotStarted, listOf(sampleSkill("c1", "C1", "c"))),
                    sampleBranch("a", "A", 0, BranchStatus.Learning, listOf(sampleSkill("a1", "A1", "a"))),
                    sampleBranch("b", "B", 1, BranchStatus.NotStarted, listOf(sampleSkill("b1", "B1", "b"))),
                ),
            )
        assertEquals(PassedNext.Branch("B"), passedNext(three, "a"))
        // From the last one, the earlier open branch "a" comes first.
        assertEquals(PassedNext.Branch("A"), passedNext(three, "c"))
    }

    @Test
    fun `a branch with no active skill is skipped`() {
        val skipped =
            sampleMap(
                listOf(
                    sampleBranch("a", "A", 0, BranchStatus.Learning, listOf(sampleSkill("a1", "A1", "a"))),
                    sampleBranch(
                        "b",
                        "B",
                        1,
                        BranchStatus.NotStarted,
                        listOf(sampleSkill("b1", "B1", "b", status = SkillStatus.Retired)),
                    ),
                    sampleBranch("c", "C", 2, BranchStatus.NotStarted, listOf(sampleSkill("c1", "C1", "c"))),
                ),
            )
        assertEquals(PassedNext.Branch("C"), passedNext(skipped, "a"))
        val onlyEmptyLeft = skipped.copy(branches = skipped.branches.filter { it.key != "c" })
        assertEquals(PathVariant.LastBranch, diagnosticPath(onlyEmptyLeft, "a").variant)
        assertEquals(PassedNext.FinalCheck, passedNext(onlyEmptyLeft, "a"))
    }

    @Test
    fun `a passed branch with a skill below a raised target still counts as open`() {
        fun map(target: Int) =
            sampleMap(
                listOf(
                    sampleBranch("a", "A", 0, BranchStatus.Learning, listOf(sampleSkill("a1", "A1", "a", level = 5))),
                    sampleBranch("b", "B", 1, BranchStatus.Passed, listOf(sampleSkill("b1", "B1", "b", level = 4))),
                ),
            ).copy(targetLevel = target)
        // Target 4: "b" is passed and at target, so "a" is the last one.
        assertEquals(PassedNext.FinalCheck, passedNext(map(4), "a"))
        assertEquals(PathVariant.LastBranch, diagnosticPath(map(4), "a").variant)
        // Target raised to 5: "b" is passed but below target, so it is the next branch.
        assertEquals(PassedNext.Branch("B"), passedNext(map(5), "a"))
        assertEquals(PathVariant.NextBranch, diagnosticPath(map(5), "a").variant)
    }

    private fun SkillBranch.withStatus(
        key: String,
        status: BranchStatus,
    ) = if (this.key == key) {
        // A passed branch is at the target, as the backend keeps it (a lower skill would reopen it).
        val atTarget = status == BranchStatus.Passed
        copy(status = status, skills = skills.map { if (atTarget) it.copy(level = tree.targetLevel) else it })
    } else {
        this
    }
}
