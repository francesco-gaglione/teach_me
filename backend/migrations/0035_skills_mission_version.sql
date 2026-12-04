-- The confirmed mission version a topic's skill map was built from. Internal
-- (not in the API): it lets the backend see that a mission was confirmed
-- after the map was saved and queue a new decomposition, even if that
-- confirmation raced with the job. NULL = no map built yet.
ALTER TABLE topics ADD COLUMN skills_mission_version INTEGER
    CHECK (skills_mission_version IS NULL OR skills_mission_version >= 1);

-- Maps that exist today were built from the mission that is current now as
-- far as we can tell: stamping them so, they are not decomposed again at
-- the first start. A topic with no confirmed mission stays NULL.
UPDATE topics SET skills_mission_version = (
    SELECT m.version FROM missions m
    WHERE m.topic_id = topics.id AND m.status = 'confirmed'
)
WHERE skills_version IS NOT NULL;
