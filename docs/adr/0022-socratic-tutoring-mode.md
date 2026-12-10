# ADR 0022 — Socratic tutoring mode

- Status: accepted
- Date: 2026-11-27
- Context: the learning loop today explains first and then tests. Lessons are pre-generated SDUI; the Grader gives no second attempt, and its feedback teaches the right idea; LearningRecords are per lesson, with free-text evidence and no stable identity across lessons; there is no per-topic mastery level; there is no diagnostic (the Tutor only asks what the person already knows); there is no final assessment and no topic-level "learned" criterion. The method is inspired by Jane Street's socratic-tutor skill (https://github.com/janestreet/agent_skills, MIT licence): ideas taken, no text copied.
- Updated: 2026-12-10, GitHub issue #73. The Open points and the contracts listed under Consequences are now specified: see the sections below.

## Problem

The owner wants a strict Socratic method, and wants to disable it on topics of their choice. The skill is only a prompt: levels are the model's judgement and the state lives in the conversation. In teach_me, strictness must be enforced by deterministic backend rules over an evidence log, with the LLM judging single answers only.

## Decision

1. **Per-topic mode.** `Topic` gets `tutoring_mode = socratic | standard`, editable from the app. New topics default to `socratic`. `standard` is today's behaviour, but evidence is still collected silently and levels are kept updated, so re-enabling does not restart from zero.
2. **Target level per topic.** The target is 4 by default; 5 must be chosen explicitly, with a simple control in the topic settings.
3. **Mastery model.** A new topic-level `Skill` entity (a flat list of 4–10 skills per topic, or for broad topics a two-level tree of 2–5 branches with 3–8 skills each; stable key, like glossary terms), with level 0–5: 0 unaware, 1 heard of it, 2 can follow along, 3 can do with help, 4 can do independently, 5 can teach it / handle edge cases. Plus an evidence log (source, outcome, whether it was unprompted, timestamp). Levels are computed by deterministic domain rules, never by the LLM. `LearningRecord` and `ReviewCard` link to their `Skill`.
4. **Level rules.** A level rises only after at least 2 independent passed checks, at least one of them unprompted recall (not right after the answer was explained). Level 5 requires passing an edge-case/adversarial question AND a teach-back explanation. A failed surprise check, or an `again` rating on an FSRS review, lowers the linked skill's level.
5. **Diagnostic.** In socratic mode it replaces the "what do you already know" question. As the skill does: probing questions from easy to hard, one at a time, no teaching until it is finished. It places the initial level of each skill. It is available both in chat with the Tutor and as an SDUI placement lesson (exercises only); the person chooses.
6. **Socratic Grader.** In socratic mode, on partial or incorrect answers to `open_answer` exercises only (closed exercises keep per-option feedback, without follow-ups), the Grader returns a narrower follow-up question instead of the answer, up to 3 follow-ups, each narrower than the previous one. "Narrower" is defined in docs/design/components/open_answer.md §S2.7.2: strictly narrower down to one fact on a minimal instance (the floor); at the floor a follow-up may move sideways to another outcome type on the same instance, never wider, never a repeat (owner decision 2026-12-05, issue #35). It explains at the fourth error, and the same idea is re-tested later from a different angle. In standard mode the Grader keeps today's single-attempt behaviour.
7. **Surprise checks.** FSRS reviews stay, but are too simple on their own. Very strict unannounced checks on earlier skills are added, both in lessons and in chat. Failure lowers the level.
8. **Final mixed assessment.** Available in chat and as an SDUI lesson; at least one question per skill plus one integrative problem. A topic is completed only when every skill is at the target level and the assessment is passed; failing returns to the teaching loop. In socratic mode this is the rule. In standard mode the final assessment is optional: the topic completes when every active skill is at the target level, or when the assessment is passed (`skills.md` §8).
9. **Where the loop lives.** Both in the Tutor chat and in SDUI lessons. Lessons stay pre-generated; the follow-up questions are the only dynamic part, shown under the exercise. Lessons open with a prediction question before the explanation. The app guides the person to use the method correctly (the imposed path: one next step at a time, out-of-path actions unavailable; when to use chat vs lesson), designed by `learning-designer`.
10. **Skill map.** Shown with levels 0–5 and an overall percentage. This supersedes design principle P9 "no scores" for the skill map; `learning-designer` revises P9.
11. **Existing topics at rollout.** Socratic mode is on. Initial levels are estimated from existing records and reviews, capped at 3 (no unprompted-recall proof yet), followed by a short confirmation diagnostic.
12. **Grader feedback length.** 200–500 characters typical, limit 800. This aligns the Grader prompt (which today says 150–350) with `design/generator-guidelines.md`.

## Consequences

- More LLM calls: follow-ups, chat diagnostic, surprise checks. Credit is limited, and the Grader has a 20 s timeout.
- Contracts to update in later stages: folders-topics, lessons, reviews, mission, sdui.
- New design work: skill map, topic settings, follow-up UI, placement and assessment lessons, guidance.
- The Grader, Tutor, Planner, Recorder and Generator prompts and their evals change.

## Open points

To be specified in the stage contracts:

- Exact evidence weighting, and what counts as "independent".
- How many levels a failure removes (default proposal: 1).
- How surprise checks are selected and how often.
- How skills are generated (Planner/Researcher at mission confirmation).
- Contract field names.

## Resolution of the open points (2026-12-10)

- **Evidence weighting and independence:** each evidence row carries `result`, `recall` and `probe` (`skills.md` §6). A promotion needs two `pass` evidences created after `level_changed_at`, in different sessions and at least 24 hours apart, one of them `unprompted`; level 5 needs an `edge_case` and a `teach_back` proof, and `closed` or `guided` evidence does not count to reach level 4 or 5 (`skills.md` §7.1, §7.2).
- **Levels removed by a failure:** a `fail` evidence lowers the level by 1, if the level is above 0 and the last demotion is older than 24 hours (rolling); there is no further penalty (`skills.md` §7.3).
- **Surprise check selection and frequency:** the backend picks the skill, first among the rechecks that are due, then among the active skills at level 2 or more not checked for 48 hours; a lesson has at most one surprise check, and in chat one is offered at most every 48 hours (`skills.md` §7.6, §7.7).
- **Skill generation:** the decomposition is produced by the job `skill_decomposition` after the research and after a confirmed mission change (`mission.md` §5, `jobs.md` §1); the `GET` of skills and next-step queue it when the map is stale, and existing Topics get their skills and estimated levels from `skill_backfill` (`skills.md` §7.5, §10).
- **Field names:** Topic `tutoring_mode` and `target_level` (`folders-topics.md` §1), SkillMap (`skills.md` §3), Skill (`skills.md` §5), evidence (`skills.md` §6).
- **Contracts updated with this resolution:** `folders-topics.md` v1.3, `lessons.md` v1.18, `reviews.md` v1.7, `mission.md` v1.7, `sdui.md` v1.12, `skills.md` v1.20, `chat.md` v1.13, `jobs.md` v1.9 (versions from the file headers).
