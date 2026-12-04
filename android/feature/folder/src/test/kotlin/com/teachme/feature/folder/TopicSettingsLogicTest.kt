package com.teachme.feature.folder

import com.teachme.core.model.SkillCompletion
import com.teachme.core.model.SkillsState
import com.teachme.core.model.Topic
import com.teachme.core.model.TopicState
import com.teachme.core.model.TutoringMode
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.time.Instant

/** The table of topic-settings.md section 4: what saving would change, from the saved Topic and the draft. */
class TopicSettingsLogicTest {
    private fun topic(
        mode: TutoringMode = TutoringMode.Standard,
        target: Int = 4,
        completion: SkillCompletion = SkillCompletion.InProgress,
        skills: SkillsState = SkillsState.Confirmed,
    ) = Topic(
        "t1",
        "f1",
        "Rust",
        TopicState.Ready,
        Instant.EPOCH,
        Instant.EPOCH,
        tutoringMode = mode,
        targetLevel = target,
        completion = completion,
        skillsState = skills,
    )

    @Test
    fun `an unchanged draft has no consequences`() {
        assertTrue(consequences(topic(), TutoringMode.Standard, 4).isEmpty)
    }

    @Test
    fun `standard to socratic with a proposed list says to confirm it first`() {
        val c = consequences(topic(skills = SkillsState.Proposed), TutoringMode.Socratic, 4)
        assertTrue(c.nextLesson)
        assertEquals(
            listOf(R.string.consequence_to_socratic_proposed, R.string.consequence_to_socratic_path),
            c.mode,
        )
        assertTrue(c.target.isEmpty())
    }

    @Test
    fun `standard to socratic with a confirmed list explains the restart from the current branch`() {
        val c = consequences(topic(skills = SkillsState.Confirmed), TutoringMode.Socratic, 4)
        assertEquals(R.string.consequence_to_socratic_confirmed, c.mode.first())
    }

    @Test
    fun `skills in preparation, or none yet, say they are being prepared and never that the topic is not ready`() {
        listOf(SkillsState.None, SkillsState.Generating).forEach {
            val c = consequences(topic(skills = it), TutoringMode.Socratic, 4)
            assertEquals(R.string.consequence_to_socratic_preparing, c.mode.first())
        }
    }

    @Test
    fun `socratic to standard drops the constraints and keeps levels`() {
        val c = consequences(topic(mode = TutoringMode.Socratic), TutoringMode.Standard, 4)
        assertEquals(
            listOf(
                R.string.consequence_to_standard_free,
                R.string.consequence_to_standard_kept,
                R.string.consequence_to_standard_final,
            ),
            c.mode,
        )
    }

    @Test
    fun `raising the target says two more proofs, and on a completed topic that it may go back to be checked`() {
        val plain = consequences(topic(), TutoringMode.Standard, 5)
        assertFalse(plain.nextLesson)
        assertEquals(
            listOf(
                R.string.consequence_target_up_proofs,
                R.string.consequence_target_up_below,
                R.string.consequence_target_kept,
            ),
            plain.target,
        )
        val completed = consequences(topic(completion = SkillCompletion.Completed), TutoringMode.Standard, 5)
        assertEquals(R.string.consequence_target_up_completed, completed.target[1])
        assertEquals(4, completed.target.size)
    }

    @Test
    fun `lowering the target recomputes the percentages, and a topic to be checked is not completed by it`() {
        val plain = consequences(topic(target = 5), TutoringMode.Standard, 4)
        assertEquals(
            listOf(
                R.string.consequence_target_down_percent,
                R.string.consequence_target_down_kept,
                R.string.consequence_target_kept,
            ),
            plain.target,
        )
        val recheck =
            consequences(topic(target = 5, completion = SkillCompletion.NeedsRecheck), TutoringMode.Standard, 4)
        assertEquals(R.string.consequence_target_down_recheck, recheck.target.last())
    }

    @Test
    fun `both controls changed give two groups and the next-lesson line once`() {
        val c = consequences(topic(mode = TutoringMode.Socratic), TutoringMode.Standard, 5)
        assertTrue(c.nextLesson)
        assertTrue(c.mode.isNotEmpty())
        assertTrue(c.target.isNotEmpty())
        assertTrue(c.mode.size <= 4 && c.target.size <= 4)
    }
}
