-- Undo of a review `again` that lowered a level (ticket 35a, reviews.md §5,
-- skills.md §7.3): the evidence row keeps the skill's values from before the
-- demotion, so the undo can put them back. Both are NULL on every other row;
-- they can also be NULL on a demoting row, when the skill had never changed
-- level (a demotion is told by level_after < level_before, never by these).
ALTER TABLE skill_evidence ADD COLUMN previous_level_changed_at TEXT;
ALTER TABLE skill_evidence ADD COLUMN previous_last_demoted_at TEXT;
