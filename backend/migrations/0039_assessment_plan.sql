-- Chat assessments (docs/contracts/chat.md §6.2, decided for #40).
--
-- `plan` is the JSON array of skill keys an assessment asks about, fixed when
-- the session starts; slots are created from it one per `next_question`. The
-- integrated problem of a final assessment waits in `integrated_text` and
-- `integrated_points` (a JSON array) until its slot's turn: written together
-- with the `preparing` -> `active` change, so an active final session always
-- has them.

ALTER TABLE tutor_sessions ADD COLUMN plan TEXT NOT NULL DEFAULT '[]';
ALTER TABLE tutor_sessions ADD COLUMN integrated_text TEXT;
ALTER TABLE tutor_sessions ADD COLUMN integrated_points TEXT;
