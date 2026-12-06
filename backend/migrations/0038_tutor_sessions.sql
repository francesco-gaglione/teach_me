-- Tutor sessions and their slots (docs/contracts/chat.md §6).
--
-- A session is one run of the Tutor in a topic. `user_id` is a copy of the
-- topic's owner, as in 0030. `for_recheck` and `last_message_at` are
-- internal (not in the API). The surprise-in-chat gap is derived from the
-- evidence, so there is no column for it.

CREATE TABLE tutor_sessions (
    id              TEXT PRIMARY KEY NOT NULL,
    topic_id        TEXT NOT NULL,
    user_id         TEXT NOT NULL,
    mode            TEXT NOT NULL CHECK (mode IN (
                        'interview', 'free', 'diagnostic', 'assessment', 'surprise')),
    assessment_kind TEXT CHECK (assessment_kind IN ('branch', 'final')),
    branch_key      TEXT,
    opened_from     TEXT NOT NULL CHECK (opened_from IN (
                        'topic', 'ask_agent', 'talk_to_tutor', 'next_step')),
    status          TEXT NOT NULL CHECK (status IN (
                        'preparing', 'active', 'finished', 'abandoned')),
    result          TEXT,
    for_recheck     INTEGER NOT NULL DEFAULT 0 CHECK (for_recheck IN (0, 1)),
    created_at      TEXT NOT NULL,
    finished_at     TEXT,
    last_message_at TEXT NOT NULL,
    CHECK ((mode = 'assessment') = (assessment_kind IS NOT NULL)),
    CHECK ((assessment_kind = 'branch') = (branch_key IS NOT NULL)),
    CHECK (for_recheck = 0 OR mode = 'surprise'),
    CHECK (status <> 'preparing' OR mode = 'assessment'),
    CHECK ((status IN ('finished', 'abandoned')) = (finished_at IS NOT NULL)),
    UNIQUE (id, user_id),
    FOREIGN KEY (topic_id, user_id) REFERENCES topics (id, user_id) ON DELETE CASCADE
) STRICT;

-- At most one open session per topic: the database settles races between
-- concurrent creations.
CREATE UNIQUE INDEX tutor_sessions_one_open_uq
    ON tutor_sessions (topic_id) WHERE status IN ('preparing', 'active');

CREATE INDEX tutor_sessions_idle_ix
    ON tutor_sessions (last_message_at) WHERE status IN ('preparing', 'active');

CREATE TABLE tutor_slots (
    id                TEXT PRIMARY KEY NOT NULL,
    session_id        TEXT NOT NULL,
    user_id           TEXT NOT NULL,
    position          INTEGER NOT NULL CHECK (position >= 0),
    kind              TEXT NOT NULL CHECK (kind IN (
                          'diagnostic', 'branch', 'final_skill', 'integrated', 'surprise')),
    skill_key         TEXT,
    difficulty        TEXT CHECK (difficulty IN ('easy', 'medium', 'hard')),
    probe             TEXT NOT NULL CHECK (probe IN ('standard', 'edge_case', 'teach_back')),
    prepared_text     TEXT,
    rubric            TEXT,
    rubric_points     TEXT,
    question_text     TEXT,
    status            TEXT NOT NULL CHECK (status IN ('open', 'pending', 'graded', 'void')),
    verdict           TEXT CHECK (verdict IN ('correct', 'partial', 'incorrect')),
    -- Plain value, not a foreign key: the history of a slot outlives edits to chat.
    answer_message_id TEXT,
    -- What the Grader told the person, kept so a retried turn gets the same words.
    feedback          TEXT,
    retry_count       INTEGER NOT NULL DEFAULT 0 CHECK (retry_count >= 0),
    created_at        TEXT NOT NULL,
    -- When `next_question` first handed the slot to the Tutor; NULL before.
    asked_at          TEXT,
    graded_at         TEXT,
    CHECK ((kind = 'integrated') = (skill_key IS NULL)),
    CHECK ((kind = 'diagnostic') = (difficulty IS NOT NULL)),
    CHECK ((kind = 'integrated') = (prepared_text IS NOT NULL)),
    CHECK ((kind = 'integrated') = (rubric_points IS NOT NULL)),
    CHECK ((kind = 'integrated') = (rubric IS NULL)),
    CHECK ((status = 'graded') = (verdict IS NOT NULL)),
    CHECK ((status = 'graded') = (graded_at IS NOT NULL)),
    CHECK (feedback IS NULL OR status = 'graded'),
    UNIQUE (session_id, position),
    FOREIGN KEY (session_id, user_id) REFERENCES tutor_sessions (id, user_id) ON DELETE CASCADE
) STRICT;

-- One question at a time: a second `open` slot is a bug.
CREATE UNIQUE INDEX tutor_slots_one_open_uq ON tutor_slots (session_id) WHERE status = 'open';

-- The session a chat message belongs to. Messages that exist today stay NULL
-- (contract: "null only for messages created before v1.4").
ALTER TABLE chat_messages ADD COLUMN session_id TEXT REFERENCES tutor_sessions (id) ON DELETE SET NULL;

-- Deleting a session (with its topic) must find its messages without a scan.
CREATE INDEX chat_messages_session_ix ON chat_messages (session_id) WHERE session_id IS NOT NULL;
