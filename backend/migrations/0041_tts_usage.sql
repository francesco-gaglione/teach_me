-- Characters spoken by an external text-to-speech engine, per UTC calendar
-- month (ADR 0025 §5): the monthly cap checks this before every call.
CREATE TABLE tts_usage (
    month TEXT NOT NULL PRIMARY KEY, -- 'YYYY-MM'
    chars INTEGER NOT NULL CHECK (chars >= 0)
) STRICT;
