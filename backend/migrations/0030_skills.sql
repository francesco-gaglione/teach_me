-- Socratic mode persistence (ADR 0022, docs/contracts/skills.md and
-- folders-topics.md section 1).

-- Topic: how it is taught, the level it aims at and where it stands. Existing
-- topics become socratic, target 4, in progress (the contract's defaults).
ALTER TABLE topics ADD COLUMN tutoring_mode TEXT NOT NULL DEFAULT 'socratic'
    CHECK (tutoring_mode IN ('socratic', 'standard'));
ALTER TABLE topics ADD COLUMN target_level INTEGER NOT NULL DEFAULT 4
    CHECK (target_level IN (4, 5));
ALTER TABLE topics ADD COLUMN completion TEXT NOT NULL DEFAULT 'in_progress'
    CHECK (completion IN ('in_progress', 'completed', 'needs_recheck'));
ALTER TABLE topics ADD COLUMN completed_at TEXT;

-- Branches and skills of a topic. `user_id` is a copy of the topic's owner and
-- the composite key makes the database refuse a row whose owner differs.
-- Keys are `[a-z0-9_]{1,40}`, unique per topic across branches AND skills (one
-- key space: both are addressed by key alone), see the triggers below.
CREATE TABLE skill_branches (
    topic_id TEXT NOT NULL,
    user_id  TEXT NOT NULL,
    key      TEXT NOT NULL,
    name     TEXT NOT NULL,
    position INTEGER NOT NULL CHECK (position >= 0),
    status   TEXT NOT NULL DEFAULT 'not_started'
             CHECK (status IN ('not_started', 'diagnosing', 'learning', 'assessment_ready', 'passed')),
    PRIMARY KEY (topic_id, key),
    FOREIGN KEY (topic_id, user_id) REFERENCES topics (id, user_id) ON DELETE CASCADE
) STRICT;

CREATE TABLE skills (
    topic_id         TEXT NOT NULL,
    user_id          TEXT NOT NULL,
    key              TEXT NOT NULL,
    branch_key       TEXT NOT NULL,
    name             TEXT NOT NULL,
    description      TEXT NOT NULL,
    position         INTEGER NOT NULL CHECK (position >= 0),
    status           TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'retired')),
    level            INTEGER NOT NULL DEFAULT 0 CHECK (level BETWEEN 0 AND 5),
    peak_level       INTEGER NOT NULL DEFAULT 0 CHECK (peak_level BETWEEN 0 AND 5),
    estimated        INTEGER NOT NULL DEFAULT 0 CHECK (estimated IN (0, 1)),
    level_changed_at TEXT,
    recheck_due_at   TEXT,
    last_demoted_at  TEXT,
    PRIMARY KEY (topic_id, key),
    FOREIGN KEY (topic_id, user_id) REFERENCES topics (id, user_id) ON DELETE CASCADE,
    FOREIGN KEY (topic_id, branch_key) REFERENCES skill_branches (topic_id, key) ON DELETE CASCADE
) STRICT;

CREATE INDEX skills_branch_ix ON skills (topic_id, branch_key, position);
CREATE INDEX skill_branches_order_ix ON skill_branches (topic_id, position);

CREATE TRIGGER skills_key_not_a_branch BEFORE INSERT ON skills
WHEN EXISTS (SELECT 1 FROM skill_branches WHERE topic_id = NEW.topic_id AND key = NEW.key)
BEGIN
    SELECT RAISE(ABORT, 'skill key duplicate');
END;

CREATE TRIGGER branch_key_not_a_skill BEFORE INSERT ON skill_branches
WHEN EXISTS (SELECT 1 FROM skills WHERE topic_id = NEW.topic_id AND key = NEW.key)
BEGIN
    SELECT RAISE(ABORT, 'skill key duplicate');
END;

-- Evidence on skills: append-only input of the level rules. `skill_key` and the
-- references (lesson, block, attempt, slot, card) are plain values, not foreign
-- keys: replacing a decomposition or deleting a lesson must not delete the
-- history. A review has no session (`session_kind = 'review'`, no id).
CREATE TABLE skill_evidence (
    id             TEXT PRIMARY KEY NOT NULL,
    topic_id       TEXT NOT NULL,
    user_id        TEXT NOT NULL,
    skill_key      TEXT NOT NULL,
    source         TEXT NOT NULL CHECK (source IN (
                       'diagnostic', 'exercise', 'follow_up', 'surprise_check',
                       'branch_assessment', 'final_assessment', 'review')),
    verdict        TEXT NOT NULL CHECK (verdict IN ('correct', 'partial', 'incorrect', 'again')),
    result         TEXT NOT NULL CHECK (result IN ('pass', 'fail', 'neutral')),
    recall         TEXT NOT NULL CHECK (recall IN ('unprompted', 'guided')),
    exercise_class TEXT NOT NULL CHECK (exercise_class IN ('open', 'closed')),
    probe          TEXT NOT NULL CHECK (probe IN ('standard', 'edge_case', 'teach_back')),
    session_kind   TEXT NOT NULL CHECK (session_kind IN ('lesson', 'chat', 'review')),
    session_id     TEXT,
    lesson_id      TEXT,
    block_id       TEXT,
    attempt_id     TEXT,
    slot_id        TEXT,
    card_id        TEXT,
    level_before   INTEGER NOT NULL CHECK (level_before BETWEEN 0 AND 5),
    level_after    INTEGER NOT NULL CHECK (level_after BETWEEN 0 AND 5),
    created_at     TEXT NOT NULL,
    CHECK ((session_kind = 'review') = (session_id IS NULL)),
    FOREIGN KEY (topic_id, user_id) REFERENCES topics (id, user_id) ON DELETE CASCADE
) STRICT;

CREATE INDEX skill_evidence_skill_ix ON skill_evidence (topic_id, skill_key, created_at, id);
