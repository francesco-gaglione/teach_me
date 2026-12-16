# Prototype #109: ElevenLabs Agents with Claude, Italian, client tool wait

Throwaway prototype for issue #109 (Map #104, ADR 0026 open points). It is not
part of `backend/` or `android/` and nothing imports it. Node 22, no dependencies.

## What it measures

| Question (#109) | How |
|---|---|
| Reply latency, Italian and English | `harness.mjs latency`: time from the last chunk of the learner's (synthetic) speech to the first agent audio chunk, over several turns |
| Barge-in | `harness.mjs bargein`: the learner talks over a long answer; time to the `interruption` event, stale audio after it, latency of the reply |
| Longest client tool wait | `harness.mjs toolwait`: the tool result is held for each wait in `--wait`, with silence streamed meanwhile; logs what the agent does during the wait and after the result, or when the call closes |
| Immediate tool return + later message | `harness.mjs resume --via contextual` (`contextual_update`) or `--via user_message` (the `[exercise_result]` user message of #106): does the agent comment the outcome and resume? |
| Italian voice quality, barge-in by ear | `server.mjs` + browser page: a real call with your microphone |

Every run writes a JSONL event log to `out/` and a summary line to `out/results.md`.
Caveats for the report: the harness uses the WebSocket transport (the Android app will
use WebRTC); latency runs from the last chunk of the clip sent, so trailing silence in a
TTS clip makes it look shorter; it includes the server's end-of-turn detection but not
playback buffering. The harness runs server-side with the key; only the browser page
plays the client role. `node setup-agent.mjs --delete <agent_id>` removes the agent and its tools.

## Keys

The API key is read from the environment only (`TEACH_ME_ELEVENLABS_API_KEY`, the
same variable as the backend, ADR 0026 §9). The browser receives only a signed URL
(WebSocket) or a conversation token (WebRTC) from `/session`; upstream errors are
logged on the server, not echoed. Check: run the server and grep its responses for the key.

`ELEVENLABS_API_KEY` and `ELEVENLABS_AGENT_ID` are accepted as fallbacks.
`ELEVENLABS_BASE_URL` (tests against a mock only) changes where the key is sent: leave it unset.

## Run

```sh
export TEACH_ME_ELEVENLABS_API_KEY=...            # never commit it
node setup-agent.mjs --list-voices                # pick an Italian-capable voice
export ELEVENLABS_VOICE_ID=...                    # agent voice; also the learner voice
node setup-agent.mjs                              # dry run: prints tools and agent
node setup-agent.mjs --apply                      # creates 3 client tools + the agent
export TEACH_ME_ELEVENLABS_AGENT_ID=...           # printed by --apply

node harness.mjs latency --lang it --turns 6
node harness.mjs latency --lang en --turns 6
node harness.mjs bargein --lang it --reps 3
node harness.mjs bargein --lang en --reps 3
node harness.mjs toolwait --wait 10,30,60,120,300,600 --tool start_exercise_wait
node harness.mjs toolwait --wait 30,130 --tool start_exercise_capped
node harness.mjs resume --via contextual --after 30
node harness.mjs resume --via user_message --after 30
node harness.mjs resume --via contextual --after 30 --lang en

node server.mjs                                   # http://localhost:8787, by-ear test (use headphones:
                                                  # speaker echo skews the page's VAD-based figures)
```

`--dry-run` on any harness command prints the estimated call minutes (TTS for the
learner clips is extra, a few hundred characters, cached in `out/clips/`). `PROTO_LLM`
picks the agent LLM (default `claude-haiku-4-5`; e.g. `claude-sonnet-4-6`).
`HARNESS_VOICE_ID` sets a different voice for the learner.

## Client tools created by setup-agent.mjs

- `start_exercise_wait`: `expects_response`, `response_timeout_secs: -1` (documented as "wait indefinitely").
- `start_exercise_capped`: `expects_response`, `response_timeout_secs: 120` (documented maximum).
- `start_exercise_now`: returns at once; the outcome arrives later as a message.

The agent allows per-conversation overrides of prompt, LLM, language, first message and
voice. `max_duration_seconds` is 1800 on the agent itself (the 30-minute limit of ADR 0026 §10).

## Documented limits to check against the runs

From the ElevenLabs docs (Dec 2026), to confirm or contradict with measurements:
`response_timeout_secs` 1–120 or -1; `turn.turn_timeout` 1–30 s, default 7 (re-prompts,
does not end the call); `silence_end_call_timeout` default -1 (off);
`max_duration_seconds` default 600, 60–7200. What happens when a tool times out is not
documented; the `toolwait` runs show it.
