-- Version and timestamps of the skill map (skills.md section 3). Until now they
-- were fixed at 1, null and null. NULL version = no decomposition yet.
ALTER TABLE topics ADD COLUMN skills_version INTEGER
    CHECK (skills_version IS NULL OR skills_version >= 1);
ALTER TABLE topics ADD COLUMN skills_proposed_at TEXT;
ALTER TABLE topics ADD COLUMN skills_confirmed_at TEXT;

-- Existing decompositions are the first version. Their real timestamps were
-- never recorded: the last update of the topic is the closest value.
UPDATE topics SET skills_version = 1
WHERE skills_state IN ('proposed', 'confirmed')
   OR EXISTS (SELECT 1 FROM skills WHERE skills.topic_id = topics.id);
UPDATE topics SET skills_proposed_at = updated_at
WHERE skills_state IN ('proposed', 'confirmed');
UPDATE topics SET skills_confirmed_at = updated_at
WHERE skills_state = 'confirmed';
