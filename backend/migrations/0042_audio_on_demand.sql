-- Audio of external voices is made only on request (ADR 0025, update
-- 2026-12-08, issue #75). Entries queued eagerly by earlier versions would make
-- the worker spend monthly characters on blocks nobody asked for: drop them.
-- A block of an external voice comes back to the queue when the app requests
-- it. Entries of local voices are untouched.
DELETE FROM audio_queue WHERE substr(voice, 1, 11) = 'elevenlabs.';
