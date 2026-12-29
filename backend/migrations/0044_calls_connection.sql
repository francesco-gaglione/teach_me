-- The backend now measures a call itself, from the moment its connection opens
-- to its end. The ElevenLabs conversation id has no reader left; calls already
-- recorded keep their duration.

ALTER TABLE calls ADD COLUMN connected_at TEXT;
ALTER TABLE calls DROP COLUMN conversation_id;
