# Contract: Skills (Socratic mode)

> Shared contract between backend and app. Owner: tech lead. Version: **v1.22** (2026-12-12).
> **v1.22:** `start` via chat with `kind = recheck` checks `409 llm_key_missing` and `409 conflict` (a Tutor reply still streaming) before any write (checks 8–9) and, when it creates the session (`201`), stores and generates an opening message: the Tutor asks the recheck question first, with no user message before it; a failed opening message is retried like any failed last message; if storing it fails, the session is abandoned and the start answers the error (decided for #99, §10; `chat.md` v1.15).
> **v1.21:** `start` with `via = chat` resumes the same-step exam session instead of refusing it: check 7 (`session_active`) applies only to an open exam session that is not the one this step would open, and a `recheck` step is not offered while its answer awaits the grade (§9 rule 3) (decided for #97: a second press on the recheck card was refused with `session_active` by the session the first press had opened).
> **v1.20:** cooldown of a chat assessment finished with a slot still `pending`: if the slot is later graded wrong, the cooldown runs 24 hours from `finished_at`, not from the grading time (§7.8) (`chat.md` §6.1); `start` via chat for `final_assessment` adopts a still-active preparation job and a race between two starts answers `409 session_active`, and the session that the losing start had already created is abandoned with `preparation_job_id = null` (§10) (decided for #55).
> **v1.19:** socratic `start` with `via = chat` answers `409 assessment_locked` by the branch's state (below target, diagnosis pending, cooldown) or the final's state, before check 4, and `not_next_step` for a branch the Topic does not have (§10 check 3) (decided for #40).
> **v1.18:** an unanswered chat assessment slot goes into `failed_skill_keys` and creates no `fail` evidence row (§7.8) (`chat.md` §6.1, v1.9).
> **v1.17:** chat assessments wired as decided for #40: result as the assessment lessons, first graded attempt of each slot, unanswered slot failed (§7.8); cooldown from `finished_at` (§7.8); `assessment_locked` also for socratic `start` of the two assessments (§10 check 3); `501 not_implemented` no longer applies to `via = chat` for them (§10) (`chat.md` §6.1).
> **v1.16:** the evidence row of a surprise-check answer given in chat takes as `id` the id of the learner's answer message in the chat (§6); diagnosis in chat (§7.4): the lesson plan order, the 2n − 12 medium-only rule in chat (no hard stop at 12 questions), the first and repeated diagnosis rule, `estimated` cleared by the placement, the medium-only placement when the follow-up is `void`, and `level_changed_at` with the placement applied at the end of the session; evidence of chat slots (surprise and diagnostic) dated by the answer message's `created_at`, also when graded late (§6); "first diagnosis" defined as no earlier diagnosis that placed the skill (§7.4).
> **v1.15:** `start` with `via = chat` implemented for `diagnostic` and for `recheck` (surprise session); `branch_assessment` and `final_assessment` with `via = chat` keep `501 not_implemented` until issue #40 (§10). `start` checks `409 session_active` and the `branch_key` of a `recheck` step (§10).
> **v1.14:** an open socratic `kind = lesson` lesson with `branch_key = null` (rows before the lesson kind existed) belongs to a branch when all its skills (`skill_keys`, or the skills cited by its exercises when empty) belong to that one branch; otherwise it matches no lesson step (§9).
> **v1.13:** first placement of a skill with no earlier diagnostic evidence (§7.4): a non-estimated skill takes `max(level, placement)` and `max(peak_level, placement)`; repeated diagnosis unchanged.
> **v1.12:** `estimated` cleared by a promotion (§7.1) or a placement (§7.4), kept by a demotion (§7.3); branch `passed` (§4) and final assessment `passed` / `cooldown` (§3) from the assessment lessons; `start` answers `501 not_implemented` only for `via = chat` (§10).
> **v1.11:** skill map without a model key served as `status = generating` with `job_id = null` until a job starts (§9, §10).
> **v1.10:** `job_id` while `generating` is the newer of the latest `skill_decomposition` and `skill_backfill` jobs, also when failed (§3); `skill_backfill` starts only when the user has a model key, and the `GET`s do not restart a failed one (§10).
> **v1.9:** skill decomposition queued by the `GET` of `skills` and `next-step` when the map is older than the confirmed mission (§10); `generating` with the `job_id` of a succeeded job after a mission change (§3).
> **v1.8:** surprise checks: at most one per lesson, and the 48-hour rule for chat (§7.7); missing probe of a level-4 skill with target 5 counted from the open, unprompted passes after `level_changed_at` (§7.7); a surprise-check answer given in chat counts once, its evidence row takes the id of the learner's chat answer (§6); the recheck candidates of the surprise-check choice (§7.7) are the skills whose `recheck_due_at` is reached (`<= now`), not those merely set.
> **v1.7:** rounding of the averages (§3, §4); `final_assessment` `available` rule (§3); `estimates_to_confirm` reason (§9); `unguided` without extra fields (§9); branch cooldown shown only by the next step (§9); `lesson_id`/`job_id` on `start` (§9, §10); `no_active_skills` (§9, §10, §11); temporary `not_implemented` on `start` (§10, §11); final assessment unlock in socratic mode also requires every branch `passed` (§7.8); ordered checks of `start` (§10); `completed_at` rule and re-application of the `target_level` rule on PATCH (§8).
> **v1.6:** evidence from lesson attempts: once per graded attempt (§6); evidence time = the attempt's `answered_at`, clamped (§6).
> **v1.5:** `average_percent` on the SkillMap (§3); raising `target_level` on a `completed` Topic recomputes completion (§8).
> **v1.4:** clarifications at the end of §9 (`none` state, `default_via`, assessment cooldown, tie-break, branch order, passed branches, `lesson_id`, `check_action`).
> **v1.3:** generation state and `job_id` rules, `proposed_at`/`confirmed_at` rules (§3), atomic confirmation (§10), branches with only retired skills (§3), `version`/`proposed_at`/`confirmed_at` null while generating (§3).
> **v1.2:** completion rules by tutoring mode (§8).
> Decision record: `docs/adr/0022-socratic-tutoring-mode.md`. All rules of `api-conventions.md` apply (prefix `/api/v1`, errors, pagination, dates, ids). Paths below omit the prefix.

## 1. Purpose and scope

- Defines the **skills** of a Topic: their levels, the evidence that moves them, the path imposed in socratic mode, and the single next step the app shows.
- Skills are generated at the end of the research, in a decomposition step that comes before the diagnosis. In socratic mode the user confirms the decomposition before the diagnosis. In standard mode the decomposition is generated **without confirmation**, only to record evidence; the user confirms it if they switch to socratic mode.
- Out of scope in this version: an endpoint for evidence (§6 has none); the mission change tool (`propose_mission_change`, owned by `mission.md`); the Topic fields listed in §3 (owned by `folders-topics.md`).

## 2. Identity (keys)

- `key`: `[a-z0-9_]{1,40}`, unique within the Topic. Same rules as the glossary terms.
- Skills and branches both have a `key`. In the API and in the tools the **key** identifies them, never an internal id.
- Levels and evidence are attached to the `skill_key`: renaming a skill (`name`) loses no level and no evidence.
- Each lesson concept, exercise and evidence record points to **one** skill. Only exception: the integrated problem of the final assessment (§7.8), which does not change levels.
- Flat structure (§3): the single branch has `key = "main"`.

## 3. SkillMap

Response of `GET /topics/{id}/skills` (§10).

| Field | Type |
|---|---|
| `topic_id` | uuid |
| `version` | int ≥ 1, or `null` while `status = generating` |
| `status` | `generating` \| `proposed` \| `confirmed` |
| `structure` | `flat` \| `tree` |
| `tutoring_mode`, `target_level`, `completion` | copied from the Topic, defined in `folders-topics.md` |
| `branches` | `[SkillBranch]`, in `position` order |
| `average_percent` | int, 0–100, rounded half up |
| `final_assessment` | `{status: locked\|available\|cooldown\|passed, available_at: datetime\|null}` |
| `job_id` | uuid of the decomposition job if `status = generating`, otherwise `null` |
| `proposed_at`, `confirmed_at` | datetime \| `null` |

- `average_percent` = average of the `percent` (§5) of the `active` skills of all branches of the Topic, computed by the backend with the same formula as `SkillBranch.average_percent` (§4), rounded half up to an integer; it is `0` when the Topic has no `active` skill. The app shows it as text only and never recomputes it.
- `structure = flat`: one branch with `key = "main"` and `name` = the Topic title truncated to 80 characters. The app does not show the branch header.
- A new `version` is created only by a confirmed mission change. Removed skills get `status = retired` and keep their level and evidence.
A branch left with no `active` skill (every skill retired by a mission change) is not returned in `branches`; its skills stay stored with their level and evidence. A returned branch lists its retired skills with `status = retired`, after the active ones. So a `flat` map is always the single branch `main`.
- While `status = generating`, `job_id` is the newer of the Topic's latest `skill_decomposition` and `skill_backfill` jobs, also when that job failed. After a mission change confirmed while the previous decomposition job is still finishing, the map can read `status = generating` with `job_id` pointing to a succeeded job, until the next `GET` of `skills` or `next-step` queues the new job. There is no failed map state: the app reads the job (`jobs.md` §3–4) and offers its retry. `job_id` is `null` only for a Topic whose job has not been started (existing topics, until `skill_backfill` starts from the `GET`).
- While `status = generating` after a mission change, `version`, `proposed_at` and `confirmed_at` are `null`; `branches` still lists the last saved map, which lessons keep using until the new version is saved. The confirmation is not available (409 `conflict`).
- `proposed_at` is set when a version is saved as `proposed`; `confirmed_at` when it is confirmed (`POST /topics/{id}/skills/confirm`). Each stays `null` until then. The first decomposition of a Topic is `version = 1`.
- `final_assessment.status = available` only when `POST /topics/{id}/next-step/start` with `kind = final_assessment` would be accepted, ignoring the reviews due: in `socratic` mode every `active` skill at `target_level` AND every branch `passed` AND no cooldown; in `standard` mode every `active` skill at `target_level` and no cooldown. Otherwise the status used for locked or cooldown (`locked` / `cooldown`, §7.8).
- `final_assessment.status = passed` once a `final_assessment` lesson has `assessment_result.status = passed` (`lessons.md` §2). It is sticky and takes precedence over the other statuses. `cooldown` while the latest failed final assessment ended less than 24 hours ago (§7.8); `available_at` is the end of that cooldown when `status = cooldown`, otherwise `null`. The end of an assessment is the moment its `lesson_completion` job computes `assessment_result` (`lessons.md` §6).

## 4. SkillBranch

| Field | Type |
|---|---|
| `key` | key |
| `name` | string, 1–80 |
| `position` | int ≥ 0 |
| `status` | `not_started` \| `diagnosing` \| `learning` \| `assessment_ready` \| `passed` |
| `average_percent` | int, 0–100, rounded half up |
| `weakest_skill_key` | key \| `null` |
| `skills` | `[Skill]` |

- `average_percent` = average of the `percent` of the `active` skills of the branch, rounded half up to an integer; it is `0` when the branch has no `active` skill.
- `weakest_skill_key` = the `active` skill with the lowest `level`; on a tie, the lowest `position`.
- `status = passed` once one of its `branch_assessment` lessons has `assessment_result.status = passed` (`lessons.md` §2). It stays `passed` even if a skill is demoted later (§7.3).

## 5. Skill

| Field | Type |
|---|---|
| `key`, `branch_key` | key |
| `name` | string, 1–80 |
| `description` | string, 1–300 |
| `position` | int ≥ 0, order within the branch |
| `status` | `active` \| `retired` |
| `level` | int, 0–5 |
| `peak_level` | int, 0–5: the highest level ever gained (not estimated) |
| `estimated` | bool: `true` while the level comes from the estimate of existing topics (§7.5); set to `false` by a promotion (§7.1) or a placement (§7.4) |
| `percent` | int, 0–100 = `round(100 × min(level, target_level) / target_level)` |
| `below_target` | bool |
| `last_checked_at` | datetime \| `null`: last evidence with `result` `pass` or `fail` (evidence with `source = review` excluded) |
| `level_changed_at` | datetime \| `null` |
| `recheck_due_at` | datetime \| `null`: recheck after an explanation (§7.6) |

- Internal fields, not exposed: `last_demoted_at` (used by §7.3) and `level_changed_at` (when the level last changed; promotions count only evidence after it, §7.1–7.2).

## 6. Evidence (internal model)

No endpoint in this version. Evidence is the input of the level rules (§7).

| Field | Values |
|---|---|
| `id`, `topic_id`, `skill_key`, `created_at` | |
| `source` | `diagnostic` \| `exercise` \| `follow_up` \| `surprise_check` \| `branch_assessment` \| `final_assessment` \| `review` |
| `verdict` | `correct` \| `partial` \| `incorrect` \| `again` (only `review`) |
| `result` | `pass` \| `fail` \| `neutral`: the effect on the levels |
| `recall` | `unprompted` \| `guided` |
| `exercise_class` | `open` \| `closed` |
| `probe` | `standard` \| `edge_case` \| `teach_back` |
| `session_kind` | `lesson` \| `chat` \| `review` |
| `session_id` | id of the lesson or of the `TutorSession` (defined in `chat.md`); `null` for reviews |
| `lesson_id`, `block_id`, `attempt_id`, `slot_id`, `card_id` | references \| `null` |
| `level_before`, `level_after` | int, 0–5 |

- **Session:** the lesson for lesson attempts; the `TutorSession` for chat. This is the identity used by "different sessions" (§7.1) and "explanation in the same session" (below).
- **From `source` and `verdict` to `result`:**
  - `exercise` and `follow_up`: `correct` → `pass`; `partial` and `incorrect` → `neutral` (teaching phase, no demotion).
  - `surprise_check`, `branch_assessment`, `final_assessment`: `correct` → `pass`; `partial` and `incorrect` → `fail`.
  - `diagnostic`: `correct` → `pass`, anything else → `neutral`. The level is set by the placement (§7.4).
  - `review`: only `again` on a record card creates evidence, with `result = fail`. Other grades, and the term cards, create no evidence.
- **No evidence** for `flashcard`, `checklist`, `prediction`, and for the integrated problem (it has no skill; its outcome lives only in the result of the final assessment, §7.8).
- **`recall = guided`** if the answer comes after a re-prompt (`attempt_number` ≥ 2), or if the same session already contained an explanation of that skill (the explanation at the fourth error in a lesson, or an explanation by the Tutor in chat). Otherwise `unprompted`. Answers from surprise checks, branch assessments and final assessments are always `unprompted`, even when the same session contains an explanation of the skill.
- **When lesson attempts write evidence (v1.6):** one evidence row per graded attempt, identified by `attempt_id`, written when the attempt gets its verdict: synchronous grading, a re-sent `pending` attempt, or the `grading` step of `lesson_completion`. A `pending` attempt writes nothing until it is graded, and an attempt never writes a second row. The evidence row's `created_at` is the attempt's `answered_at` (when the learner answered), clamped so it is never before the lesson's `created_at` and never after the time the row is written; a row written later (a retry, the completion sweep) keeps that time. Reason: answers given offline on different days keep their days for "a day apart" (§7.1), and a client clock cannot date an answer before its lesson existed or in the future. `source = follow_up` for an `open_answer` attempt with `attempt_number` ≥ 2 in a socratic lesson; `source = exercise` otherwise (closed exercises included, also on their second attempt, which is `guided`). Evidence is written in both modes, against the skill named by the exercise's `skill` field if it is an `active` skill of the Topic, whether the decomposition is confirmed or still `proposed`; an exercise without `skill`, or whose key matches no active skill, writes no evidence. Attempts on `surprise_check`, `diagnostic`, `branch_assessment` and `final_assessment` blocks follow their own rules (§7.4, §7.7, §7.8).
- A surprise-check answer given in chat counts once per answer: its evidence row `id` is the `id` of the learner's answer message in the chat (`chat.md` §6.2, `answer_message_id`). Its `created_at`, like that of a diagnostic answer given in chat, is the `created_at` of the learner's answer message, not the grading time, also when graded late (`chat.md` §6.2).
- **`exercise_class`:** `closed` for `quiz_single`, `quiz_multi`, `fill_blank`, `order_steps`; `open` for `open_answer` and for answers in chat.
- **`probe`:** `edge_case` and `teach_back` are the two proofs needed for level 5 (§7.2). They are produced by `open_answer` exercises with that `probe`, and by surprise checks.

## 7. Level rules

### 7.1 Promotion

- Promotion from level L to L+1 (with L+1 ≤ `target_level`) needs **two** `pass` evidences created after `level_changed_at`, in **different sessions**, with `created_at` at least **24 hours** apart, at least one of them `unprompted`.
- To reach level 4 or 5, `closed` evidence and `guided` evidence do not count.
- A promotion of a skill with `estimated = true` sets `estimated = false`: the level no longer comes from the estimate.

### 7.2 Level 5

- Level 5 is reached from 4 only if `target_level = 5`, with the same two independent evidences; one of them with `probe = edge_case` and the other with `probe = teach_back`.
- `level` never exceeds `target_level`. If the target drops from 5 to 4, a level 5 already gained stays.

### 7.3 Demotion

- A `fail` evidence lowers the level by 1 if `level > 0` and `last_demoted_at` is empty or older than 24 hours.
- "Per day" means **24 hours rolling**, with no time zone.
- No minimum beyond 0. Exhausting the 3 re-prompts does not lower the level.
- A demotion does not change `estimated`.
- Applies whatever the source: `again` on a review, a wrong surprise check, a wrong answer in a branch or final assessment.

### 7.4 Diagnosis

- **Placement in chat** (adaptive, the Tutor chooses the next question):
  - medium question right → hard question: right **3**, wrong **2**;
  - medium question wrong → easy question: right **1**, wrong **0**.
- In chat the plan is the lesson plan: medium first, then hard if right, easy if wrong. The same 2n − 12 rule of the lesson form applies: the last 2n − 12 skills get only the medium question. For n ≥ 12 every skill gets exactly one medium question, so a chat diagnostic may exceed 12 questions: the "12 questions" figure is not a hard stop in chat.
- **Placement as a lesson** (fixed set: one medium and one hard question per skill):
  - both right **3**; only one right **2**; none right **0**.
- `partial` counts as wrong for placement.
- **First placement**: the skill has no diagnostic evidence from an earlier diagnosis. A skill with no answered question is not placed.
  - Skill with `estimated = true`: the placement applies even if it is lower (confirms or lowers the estimate). Unchanged.
  - Skill with `estimated = false`: `level = max(level, placement)` and `peak_level = max(peak_level, placement)`. A fresh skill takes its placement; a skill that already has progress is never lowered.
- An earlier diagnosis, in chat or as a lesson, is one that placed the skill: a finished chat diagnostic session whose slots placed it, or a completed lesson diagnostic. Evidence from an abandoned or unfinished chat session, or from a lesson that was not completed, never makes a placement a repeat.
- A placement is written as a compare-and-set on the skill's level state (`level`, `peak_level`, `estimated`, `level_changed_at`, `recheck_due_at`, `last_demoted_at`) and re-decided against the stored state on conflict: a demotion committed while the placement is being decided is never overwritten.
- A placement, in chat or as a lesson, sets `estimated = false` on the skills it places. In chat, a skill still `pending` at the end of the session keeps `estimated = true` until it is placed late.
- **Repeated diagnosis** (any placement that is not the first one): `level = max(level, min(placement, peak_level))`. A repeated diagnosis restores only the skills that were demoted; it never raises them above what was already gained.
- In chat, if the follow-up slot is `void`, the skill is placed on the medium question alone, as for a pending medium question (`chat.md` §6.5).
- In chat, `level_changed_at` = `created_at` of the earliest passing diagnostic evidence of the session, which is also the diagnostic evidence that counts as the first check (otherwise the `created_at` of the last answer), set only when the level moves. Diagnostic evidence is written during the session without moving the level (`level_before == level_after`); the placement is applied at the end of the session. At the end the branch moves from `not_started` or `diagnosing` to `learning`.
- `pass` evidences of the diagnosis count as **one** evidence toward the level after the placement.
- A repeated diagnosis never raises a level by itself: two diagnostic evidences never form an independent pair; a diagnostic evidence can pair only with a later non-diagnostic one.
- Lesson form: 2 questions per skill, at most **12 questions per branch**. With more than 6 skills in a branch, the **2n − 12** skills with the highest `position` (n = number of skills in the branch) get only the medium question (7 skills → 2, 10 skills → 8); for them the placement is medium right → **2**, wrong → **0**.
- Diagnosis is mandatory as the first step of every branch in socratic mode. It can be repeated, under the rule above. No explanation before the diagnosis is finished.

### 7.5 Estimate for existing topics

Applies to Topics that were `ready` before skills existed, when their decomposition is generated by the `skill_backfill` job (§10), in any mode. Set `estimated = true` and `peak_level = 0`.

- no record → level 0;
- at least one record `demonstrated` or `misconception_corrected` → level 2;
- two or more records with successful FSRS reviews and no `again` in the last **30 days** → level 3.

The estimate is capped at level 3. The confirmation diagnosis (§7.4) follows as a normal diagnosis.

### 7.6 Recheck after an explanation

- When a lesson explains a skill (fourth error on an `open_answer`), `recheck_due_at = now + 24 h`.
- `recheck_due_at` is cleared by the first `surprise_check` recorded on that skill, passed or not.

### 7.7 Choice of the skill for a surprise check

Surprise checks exist only in socratic mode. Order of choice:

1. first the skills whose `recheck_due_at` is reached (`<= now`), from the oldest due date; a skill whose recheck is set but not yet reached is no candidate, since it was just explained;
2. then, among the `active` skills with `level` ≥ 2 and `last_checked_at` empty or older than **48 hours**: the highest `level`; on a tie, the one checked longest ago; then the lowest `position`.

Frequency: at most one surprise check per lesson, chosen when the lesson is generated. In chat, a surprise check is offered only when the person opens the Tutor on the topic and the topic has no `surprise_check` evidence with `session_kind = chat` from the last **48 hours** (strictly older counts as none); the time is derived from the evidence, there is no stored field.

- For a skill at level 4 with target 5, the surprise check uses the `probe` (`edge_case` or `teach_back`) still missing.
- The missing probe is counted from the open, unprompted passes (reviews excluded) after `level_changed_at`; when neither or both probes are present, the check uses `edge_case`.
- The backend's choice is authoritative: when a lesson is saved, the `skill` and `probe` of its `surprise_check` open_answer are overwritten with the skill and probe the backend chose, whatever the Generator wrote.
- If no skill is a candidate, there is no surprise check.

### 7.8 Branch and final assessments

- **Unlock:** all `active` skills of the branch are at `target_level`. The final assessment unlocks when all `active` skills of the Topic are at `target_level` and, in `socratic` mode, every branch is `passed`; in `standard` mode the skills condition alone applies (§3, §9 rule 7).
- **Outcome:** passed if all answers are `correct` and, in the final assessment, the integrated problem has all the points of its rubric. (decided for #40, also for chat assessments, `chat.md` §6.1) A slot unanswered at the end counts as failed, its skill goes into `failed_skill_keys` (`lessons.md` §6), and it creates no `fail` evidence row (decided for #40, v1.9, `chat.md` §6.1); only the first graded attempt of each slot counts; `passed` = every answered slot `correct`, and for `integrated` also all rubric points met (`partial` is not passed).
- Each wrong answer creates its `fail` evidence immediately, so the demotion happens at evaluation time, even if the assessment is abandoned.
- Correct answers in an assessment count as spontaneous recall (`unprompted`) for their skill, even when the assessment as a whole is not passed.
- Answers from surprise checks, branch assessments and final assessments are always `unprompted`, even when the same session contains an explanation of the skill.
- After a failed assessment: `cooldown` of 24 hours from its `finished_at` (decided for #40: the same for chat assessments; decided for #55: for a chat assessment that finished with a slot still `pending`, `passed` = null and no cooldown yet, if the slot is later graded wrong and `passed` becomes `false`, the cooldown still runs 24 hours from the session's `finished_at`, not from the grading time, so it may already be over); it is repeated when the skills are at `target_level` again.
- The integrated problem is graded with a points rubric generated with the problem. Partial = not passed. It does not change levels.

## 8. Topic completion

- `completion`: `in_progress` \| `completed` \| `needs_recheck`.
- `in_progress` → `completed`:
  - `socratic`: the final assessment is passed, with all `active` skills at `target_level`;
  - `standard`: all `active` skills are at `target_level` (no assessment needed), or the final assessment is passed.
- `completed` → `needs_recheck`: 2 or more `active` skills fall below `target_level` (both modes).
- `needs_recheck` → `completed`:
  - `socratic`: only a new passed final assessment;
  - `standard`: all `active` skills are back at `target_level`, or a final assessment is passed.
- A Topic with no `active` skills never completes.
- `completed_at` is set when the Topic becomes `completed` and is `null` whenever `completion` is not `completed` (`in_progress` or `needs_recheck`).
- Changing `target_level`: a PATCH carrying `target_level` on a `completed` Topic re-applies the rule `completed` → `needs_recheck` above, measured against the new target (2 or more `active` skills below the new `target_level` → `needs_recheck`), even when the value is unchanged, so that a retried request converges. Lowering `target_level` never completes a Topic by itself.
- Changing `tutoring_mode` does not recompute `completion` by itself: the rules above apply at the next skill-level change or assessment result.
- Branches already `passed` stay `passed`.

## 9. NextStep

Response of `GET /topics/{id}/next-step` (§10).

| Field | Type |
|---|---|
| `kind` | `confirm_skills` \| `reviews` \| `recheck` \| `diagnostic` \| `lesson` \| `branch_assessment` \| `final_assessment` \| `wait` \| `completed` \| `unguided` |
| `reason` | `skills_to_confirm` \| `skills_generating` \| `reviews_due` \| `recheck_due` \| `branch_start` \| `estimates_to_confirm` \| `skills_below_target` \| `branch_ready` \| `topic_ready` \| `lesson_generating` \| `assessment_cooldown` \| `needs_recheck` \| `all_done` \| `standard_mode` |
| `branch_key` | key \| `null` |
| `skill_key` | key \| `null` (for `recheck`) |
| `lesson_id` | uuid \| `null`: lesson already generated and not completed, to continue |
| `job_id` | uuid \| `null`: job to wait for when `kind = wait` |
| `available_at` | datetime \| `null`: end of the cooldown when `kind = wait` |
| `due_count` | int \| `null`: reviews due when `kind = reviews` |
| `via` | subset of `["chat","lesson"]`: the possible modes |
| `default_via` | `chat` \| `lesson` \| `null`: the last choice (`Topic.last_check_via`, defined in `folders-topics.md`) |

- `reason` is a code; the app translates it.
- `via` is `["chat","lesson"]` for `diagnostic`, `branch_assessment` and `final_assessment`; `["chat"]` for `recheck` (one question in chat, mode `surprise`); `["lesson"]` for `lesson`; `[]` for the others.

**Algorithm.** The first rule that applies wins:

1. decomposition being generated → `wait` / `skills_generating`; proposed and not confirmed → `confirm_skills` / `skills_to_confirm`;
2. reviews of the Topic due (`GET /reviews/due?topic_id=`) → `reviews` / `reviews_due`;
3. a `recheck_due_at` already past → `recheck` / `recheck_due`;
   - a skill whose recheck answer was given and is awaiting its grade (its slot in a closed `for_recheck` session is `pending`) is not offered as `recheck` until the grade settles; the step falls through to the next rule. While the grade stays pending (the grading job retries it), the skill is not offered as recheck;
4. a `lesson_generation` in progress → `wait` / `lesson_generating`;
5. `completion = completed` → `completed` / `all_done`;
6. **current branch** = the first by `position` with an `active` skill below target, or not yet `passed`:
   - if it has no finished diagnosis, or has `estimated` skills, and is not `passed` → `diagnostic` / `branch_start`, but `estimates_to_confirm` instead of `branch_start` when at least one `active` skill of the branch is still `estimated` (an existing Topic after `skill_backfill`, §7.5);
   - with skills below target → `lesson` / `skills_below_target`;
   - all skills at target but branch not `passed` → `branch_assessment` / `branch_ready`, or `wait` / `assessment_cooldown`;
7. all branches `passed` and all skills at target → `final_assessment` (reason `topic_ready` or `needs_recheck`), or `wait` / `assessment_cooldown`.

- In standard mode the endpoint answers `kind = unguided`, `reason = standard_mode`, and no action is blocked. The `unguided` step carries no extra field: the optional final assessment is read from `GET /topics/{id}/skills`, `final_assessment.status` (§3).

**Clarifications**

- The internal state with no skills yet (no model key, or no job started) is served as `status = generating` with `job_id = null` (§10), so a topic in that state is treated like `generating`: `wait` / `skills_generating` (rule 1).
- `default_via` is filled only when the last choice is one of the step's `via`; otherwise it is null. The app must not assume it is always present.
- The assessment cooldown ends 24 h after the most recent failed assessment of the same scope (the branch, or the final); a failure on one scope never blocks another. At exactly 24 h the assessment is available.
- On equal due dates, rule 3 picks the recheck by branch position, then skill position.
- Branches are taken in position order. A branch with no active skill is skipped even when it is not passed. A confirmed Topic with no `active` skill at all has no next step: `GET /topics/{id}/next-step` and `POST /topics/{id}/next-step/start` answer `409 no_active_skills` (§10).
- A passed branch whose skill drops below target becomes the current branch again; its next step is a lesson, not a diagnostic.
- `lesson_id` points only at a lesson of the step's own kind (diagnostic, lesson, branch assessment, final assessment) on that branch; when several are open, the most recently created.
- An open socratic lesson with `kind = lesson` and `branch_key = null` (rows created before the lesson kind existed) counts as belonging to a branch when all its skills (`skill_keys`, or the skills cited by its exercises when `skill_keys` is empty) belong to that one branch; otherwise it matches no lesson step.
- §10 `check_action` also refuses a request whose `via` the step does not offer (409 `not_next_step`). Kinds that §10 marks as not startable are refused as §10 says, before the path check.
- The 24-hour cooldown after a failed branch assessment is shown only by the next step: `kind = wait`, `reason = assessment_cooldown`, `available_at`. `SkillBranch` has no cooldown field (§4). The final assessment cooldown is also shown in `SkillMap.final_assessment` (§3).
- `lesson_id` and `job_id` on a step: the app opens the lesson in `lesson_id` (or follows the job in `job_id`) directly; `start` is not called to resume. `start` on a step that already has a `lesson_id` or `job_id` answers `409 conflict`.

## 10. Endpoints

| Method and path | Effect |
|---|---|
| `GET /topics/{id}/skills` | `200 SkillMap`. On a `ready` Topic without decomposition, starts the job `skill_backfill` once and answers with `status = generating`, but only when the user has a model key. Until a job starts (no key, or no job yet) the map is served as `status = generating` with `job_id = null`; without a key nothing is written, and the first `GET` after a key is added starts it. While it waits, the app re-reads the map and gives up after its bounded reloads (`design/screens/skill-map.md` §3.2). A failed `skill_backfill` is not restarted by the `GET`s: the user retries the job (`jobs.md` §3–4). This side effect of a `GET` is intended and idempotent: the job is started once. The same `GET` also queues the job `skill_decomposition`, once, when the map (`proposed`, `confirmed`, or `generating` with no active job) was built from a mission version older than the Topic's confirmed mission and the user has a model key; the mission version the map was built from is internal and not in the API. Like `skill_backfill`, this side effect is intended and idempotent. |
| `POST /topics/{id}/skills/confirm` | Body `{"version": n}` → `200 SkillMap`. A version not open gives `409 conflict`, as `mission/confirm`. The confirmation is atomic: it applies only if the map is still `proposed` at write time; a concurrent second confirmation gets the same `409 conflict`. |
| `GET /topics/{id}/next-step` | `200 NextStep`. Also starts `skill_backfill` if needed (same rule as above), and queues `skill_decomposition` under the same condition as `GET /topics/{id}/skills`. On a confirmed Topic with no `active` skill: `409 no_active_skills`. |
| `POST /topics/{id}/next-step/start` | Body `{"kind", "branch_key", "via"}`. The backend recalculates the next step; if it does not match, answers `409 not_next_step`. Result: `202 {"via": "lesson", "job": Job}` (job `lesson_generation` of the lesson of the right type), or `201 {"via": "chat", "session": TutorSession}`, or `200 {"via":"chat","session"}` when a same-step exam session is resumed (check 7). Saves `via` in `Topic.last_check_via`. For a chat recheck that creates the session, the opening message is stored and generated (rule below the list). A `kind` that cannot be started (`confirm_skills`, `reviews`, `wait`, `completed`, `unguided`) gives `422 validation_failed` with `issue: invalid`. The checks run in the order of the numbered list below. |

Checks of `start`, in this order; the first one that fails gives the answer:
1. `422 validation_failed` (`issue: invalid`) for a malformed body or a `kind` that is never startable (`confirm_skills`, `reviews`, `wait`, `completed`, `unguided`);
2. `409 no_active_skills` on a confirmed Topic with no `active` skill;
3. standard mode: a `kind` other than `final_assessment`, or a final assessment locked or in cooldown → `409 assessment_locked`; socratic mode, `via = chat` (decided for #40): `409 assessment_locked` when, for `kind = final_assessment`, the final assessment is locked or in cooldown, and when, for `kind = branch_assessment`, the branch named by `branch_key` is below target, has a diagnosis pending (the branch diagnosis not finished, §7.4), or is in cooldown (§7.8). A branch the Topic does not have does not fail here: it falls through to check 4 (`409 not_next_step`). This check runs before check 4, as in standard mode;
4. socratic mode: `kind` or `via` not offered by the next step → `409 not_next_step`;
5. the step already has a `lesson_id` or `job_id` (§9) → `409 conflict`;
6. temporary: `501 not_implemented` in the cases of the rule below;
7. `via = chat`: `409 session_active` if an open exam session exists that is not the one this step would open (`diagnostic`, `assessment`, or a surprise session for a `recheck`, `chat.md` §6.1; see the rule below the list), before `via` is saved;
8. `via = chat`, `kind = recheck` only: `409 llm_key_missing` when the owner has no LLM key (`users.md` §3);
9. `via = chat`, `kind = recheck` only: `409 conflict` when a Tutor reply of the Topic is still `streaming` (the same code as `chat.md` §2);
10. success: `202` (lesson), `201` (chat), or `200` (chat, resumed session of check 7).

- A refused start, at any of the checks above, writes nothing.
- (decided for #99, v1.22) Opening turn of a recheck: when checks 8–9 pass and `start` via chat with `kind = recheck` creates the session (`201`), the backend stores, in the same step, an `assistant` message (`chat.md` §1) with the new session's `session_id`, status `streaming` and no `user` message before it, and generates it in the background like a reply (`chat.md` §3). The Tutor's first message asks the recheck question. A `200` resume creates no opening message, and neither does the loser of a double tap. If storing the opening message fails after the session was created, the session is abandoned with no recheck outcome recorded, and the start answers the error. A failed opening message is retried with `POST /topics/{id}/messages/{message_id}/retry` (`chat.md` §2) and keeps its id. The opening turn is preceded, for the model only, by a synthetic user turn ("kickoff") that is never stored nor shown; its text is in `backend/prompts/tutor/opening.md`. Only `recheck` has an opening turn; the other sessions started from the card do not (follow-up open).
- (decided for #55) `via = chat`, `kind = final_assessment`: a start after abandoning a `preparing` final assessment adopts the `assessment_preparation` job still active (queued or running) (`chat.md` §6.1) and is accepted. A start that loses a race with a concurrent start answers `409 session_active`.
- The one exception is a `final_assessment` start via chat that loses the enqueue race with a concurrent start: by then it has already closed the session it replaces and created its own, so it abandons that new session (with `preparation_job_id = null`) and answers `409 session_active`. Every refusal before the enqueue writes nothing.
- Check 7 (`session_active`) applies only to an open exam session that is not the one this step would open. When `via = chat` and the topic's live session is the exam session this same step opens, `start` resumes it instead of refusing: `200 {"via":"chat","session"}`, the same body as a creation (`201`). Nothing is written (no session, no slot, `last_check_via` unchanged). 'The same step' means: `recheck`: a surprise session `for_recheck` whose slot is on the step's `skill_key`; `diagnostic`: a diagnostic session on the step's `branch_key`; `branch_assessment`: a branch assessment session on the step's `branch_key`; `final_assessment`: a final assessment session. Any other open exam session (another kind, branch or skill) still answers `409 session_active`.
- For a `recheck` step, `branch_key` in the body is the branch of the skill to recheck (§9).
- In standard mode `start` accepts only `final_assessment`, when it is unlocked; otherwise `409 assessment_locked`.
- **Temporary: `501 not_implemented`.** Until the remaining flows are wired, `start` that passes all the checks above answers `501 not_implemented`, instead of the `202` or `201` result of the table, in this case: a `recheck` without `via = chat` (a recheck is a chat-only step). `via = lesson` is wired for `lesson`, `diagnostic`, `branch_assessment` and `final_assessment` (`202`); `via = chat` for `diagnostic`, for `recheck` (surprise session, `chat.md` §6.1) and, as decided for #40, for `branch_assessment` and `final_assessment` answers `201` with the `TutorSession` on creation, and `200` with the same-step session when it resumes it (check 7). The rule is temporary and is removed when those flows are implemented.

## 11. Errors

Error bodies and the code table are defined in `api-conventions.md` §7. The codes added by this contract:

- `409 not_next_step`, `409 skills_not_confirmed`, `409 assessment_locked`, `409 attempt_pending`, `409 session_active`, `409 no_active_skills`, `409 llm_key_missing`;
- `422 validation_failed` with issues `attempt_limit` and `out_of_order` (`api-conventions.md` §7).
- `501 not_implemented`, temporary (§10).
