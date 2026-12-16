// Scripted WebSocket harness: plays pre-generated speech into a real agent
// conversation and logs timings. Every number in the report comes from the
// JSONL logs this writes to out/.
//
//   node harness.mjs latency  --lang it --turns 4
//   node harness.mjs bargein  --lang en --reps 2
//   node harness.mjs toolwait --wait 10,30,60,120,300 --tool start_exercise_wait
//   node harness.mjs resume   --via contextual   --after 30
//   node harness.mjs resume   --via user_message --after 30
//   add --dry-run to print the plan and the estimated call minutes only.
import { mkdir, readFile, writeFile, appendFile } from 'node:fs/promises';
import { createHash } from 'node:crypto';
import { signedUrl, xi, LLM } from './lib.mjs';

const argv = process.argv.slice(2);
const scenario = argv[0];
const opt = (name, def) => { const i = argv.indexOf('--' + name); return i > 0 ? argv[i + 1] : def; };
const flag = (name) => argv.includes('--' + name);
const lang = opt('lang', 'it');
if (!['it', 'en'].includes(lang)) { console.error('--lang it | en'); process.exit(2); }
const OUT = new URL('./out/', import.meta.url);
await mkdir(new URL('clips/', OUT), { recursive: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ---------- texts ----------
const T = {
  it: {
    teacher: "Sei un insegnante di biologia in una chiamata vocale. Parla in italiano. Rispondi in una o due frasi brevi.",
    first: 'Ciao! Oggi parliamo della cellula.',
    turns: ["Che cos'è una cellula?", 'E il nucleo a cosa serve?', "Quanto è grande una cellula, più o meno?", 'Puoi farmi un esempio di cellula?', 'A cosa servono i mitocondri?', 'Grazie, è tutto chiaro.'],
    long: 'Spiegami in modo molto dettagliato come funziona la fotosintesi, passo per passo.',
    interrupt: "Aspetta, scusa, ho una domanda: che cos'è la clorofilla?",
    toolPrompt: (tool) => "Sei un insegnante di biologia in una chiamata vocale. Parla in italiano, frasi brevi. Quando l'allievo dice che è pronto per l'esercizio, chiama subito lo strumento " + tool + " con block_id \"ex1\" e non dire altro finché non arriva l'esito. Quando arriva l'esito, o un messaggio che inizia con [exercise_result], commenta l'esito in una frase e poi spiega il passo successivo: il ruolo dei mitocondri.",
    toolFirst: "Ciao! Dimmi quando sei pronto per l'esercizio.",
    ready: "Sono pronto per l'esercizio.",
  },
  en: {
    teacher: 'You are a biology teacher on a voice call. Speak English. Answer in one or two short sentences.',
    first: 'Hi! Today we talk about the cell.',
    turns: ['What is a cell?', 'And what does the nucleus do?', 'How big is a cell, roughly?', 'Can you give me an example of a cell?', 'What are mitochondria for?', 'Thanks, that is clear.'],
    long: 'Explain to me in great detail how photosynthesis works, step by step.',
    interrupt: 'Wait, sorry, I have a question: what is chlorophyll?',
    toolPrompt: (tool) => 'You are a biology teacher on a voice call. Speak English, short sentences. When the learner says they are ready for the exercise, call the tool ' + tool + ' with block_id "ex1" right away and say nothing else until the outcome arrives. When the outcome arrives, or a message starting with [exercise_result], comment on it in one sentence and then explain the next step: what mitochondria do.',
    toolFirst: 'Hi! Tell me when you are ready for the exercise.',
    ready: 'I am ready for the exercise.',
  },
}[lang];
const RESULT = '[exercise_result] block ex1: outcome correct, the learner chose B (mitochondria produce energy).';

// ---------- plan / dry run ----------
const waits = opt('wait', '10,30,60,120,300').split(',').map(Number);
const plan = {
  latency: () => Number(opt('turns', 4)) * 15 + 20,
  bargein: () => Number(opt('reps', 2)) * 45 + 20,
  toolwait: () => waits.reduce((s, w) => s + w + 60, 0),
  resume: () => Number(opt('after', 30)) + 60,
}[scenario];
if (!plan) { console.error('scenario: latency | bargein | toolwait | resume'); process.exit(2); }
const estMin = plan() / 60;
console.log(scenario + ' lang=' + lang + ' llm=' + LLM + ': about ' + estMin.toFixed(1) + ' call minutes (~$' + (estMin * 0.08).toFixed(2) + ' at $0.08/min, plus LLM tokens)');
if (flag('dry-run')) process.exit(0);

// ---------- speech clips (ElevenLabs TTS, cached) ----------
const userVoice = process.env.HARNESS_VOICE_ID ?? process.env.ELEVENLABS_VOICE_ID;
async function clip(text, rate) {
  if (!userVoice) throw new Error('Set HARNESS_VOICE_ID or ELEVENLABS_VOICE_ID for the learner voice');
  const key = createHash('sha1').update(userVoice + rate + text).digest('hex').slice(0, 16);
  const path = new URL('clips/' + key + '.pcm', OUT);
  try { return await readFile(path); } catch {}
  const pcm = await xi('/v1/text-to-speech/' + userVoice + '?output_format=pcm_' + rate,
    { method: 'POST', raw: true, body: { text, model_id: 'eleven_flash_v2_5' } });
  // Trim leading and trailing silence, so timings start at the first voiced
  // sample and the reply latency is measured from the last voiced one.
  const voiced = (i) => Math.abs(pcm.readInt16LE(i)) > 500;
  let a = 0, b = pcm.length - 2;
  while (a < b && !voiced(a)) a += 2;
  while (b > a && !voiced(b)) b -= 2;
  const pad = Math.round(rate * 0.05) * 2; // keep 50 ms either side
  const trimmed = Buffer.from(pcm.subarray(Math.max(0, a - pad), Math.min(pcm.length, b + 2 + pad)));
  await writeFile(path, trimmed);
  return trimmed;
}

// ---------- one conversation ----------
class Call {
  constructor(name, override) {
    this.name = name; this.override = override; this.t0 = Date.now(); this.events = [];
    this.queue = []; this.playEnd = 0; this.lastAudioAt = 0; this.closed = null;
    this.speechStart = 0; this.speechEnd = 0; this.awaitReply = false; this.lat = [];
    this.interruptions = []; this.lastInterruptId = -1; this.staleAudio = 0; this.toolCalls = [];
    this.agentText = []; this.listeners = new Set();
  }
  t() { return Date.now() - this.t0; }
  rec(kind, data = {}) { const e = { t: this.t(), kind, ...data }; this.events.push(e); for (const l of this.listeners) l(e); return e; }
  until(pred, ms) {
    return new Promise((resolve) => {
      const done = (v) => { clearTimeout(to); this.listeners.delete(l); resolve(v); };
      const l = (e) => { if (pred(e)) done(e); };
      const to = setTimeout(() => done(null), ms);
      this.listeners.add(l);
    });
  }
  async open() {
    this.ws = new WebSocket(await signedUrl());
    this.ws.onmessage = (m) => this.onMsg(JSON.parse(m.data));
    this.ws.onclose = (c) => { this.closed = { code: c.code, reason: c.reason }; this.rec('closed', this.closed); clearInterval(this.mic); };
    await new Promise((r, j) => { this.ws.onopen = r; this.ws.onerror = j; });
    this.send({ type: 'conversation_initiation_client_data', conversation_config_override: this.override });
    const meta = await this.until((e) => e.kind === 'metadata', 15000);
    if (!meta) throw new Error('no conversation_initiation_metadata');
    this.inRate = Number(String(meta.input).replace('pcm_', ''));
    this.outRate = Number(String(meta.output).replace('pcm_', '')) || 16000;
    if (!this.inRate) throw new Error('unsupported input format ' + meta.input);
    const chunk = this.inRate * 2 / 10; // 100 ms of 16-bit mono
    const silence = Buffer.alloc(chunk);
    this.mic = setInterval(() => {
      let buf = silence;
      if (this.queue.length) {
        const head = this.queue[0];
        buf = head.subarray(0, chunk); this.queue[0] = head.subarray(chunk);
        if (!this.queue[0].length) this.queue.shift();
        if (buf.length < chunk) buf = Buffer.concat([buf, silence.subarray(buf.length)]);
        if (!this.queue.length) { this.speechEnd = this.t(); this.awaitReply = true; this.rec('speech_end'); }
      }
      if (this.ws.readyState === 1) this.send({ user_audio_chunk: buf.toString('base64') });
    }, 100);
    // Wait for the greeting (first_message) to start, so idle() does not
    // return before it and the greeting is not taken for a reply.
    if (!this.lastAudioAt && !(await this.until((e) => e.kind === 'first_audio', 15000))) this.rec('no_greeting');
  }
  send(o) { if (this.ws.readyState === 1) this.ws.send(JSON.stringify(o)); }
  onMsg(m) {
    switch (m.type) {
      case 'conversation_initiation_metadata': {
        const e = m.conversation_initiation_metadata_event;
        this.conversationId = e.conversation_id;
        this.rec('metadata', { id: e.conversation_id, input: e.user_input_audio_format, output: e.agent_output_audio_format });
        break;
      }
      case 'ping': setTimeout(() => this.send({ type: 'pong', event_id: m.ping_event.event_id }), m.ping_event.ping_ms ?? 0); break;
      case 'audio': {
        const a = m.audio_event; const now = this.t();
        if (a.event_id <= this.lastInterruptId) { this.staleAudio++; break; }
        const ms = Buffer.from(a.audio_base_64, 'base64').length / (this.outRate * 2) * 1000;
        if (this.awaitReply) {
          this.awaitReply = false; const l = now - this.speechEnd; this.lat.push(l);
          this.rec('first_audio', { latency_ms: l });
        } else if (now > this.playEnd + 300) this.rec('first_audio', {});
        this.playEnd = Math.max(this.playEnd, now) + ms; this.lastAudioAt = now;
        break;
      }
      case 'agent_response': this.agentText.push(m.agent_response_event.agent_response); this.rec('agent', { text: m.agent_response_event.agent_response }); break;
      case 'agent_response_correction': this.rec('agent_correction', { text: m.agent_response_correction_event?.corrected_agent_response }); break;
      case 'user_transcript': this.rec('user', { text: m.user_transcription_event.user_transcript }); break;
      case 'interruption': {
        // awaitReply is set again at speech_end, so the reply is timed from the end of the learner's clip.
        this.lastInterruptId = m.interruption_event.event_id; this.playEnd = this.t();
        this.interruptions.push(this.t()); this.rec('interruption', { since_speech_start_ms: this.t() - this.speechStart });
        break;
      }
      case 'client_tool_call': this.toolCalls.push(m.client_tool_call); this.rec('tool_call', m.client_tool_call); break;
      case 'vad_score': break;
      default: this.rec('other', { type: m.type, body: JSON.stringify(m).slice(0, 300) });
    }
  }
  async say(text) {
    const pcm = await clip(text, this.inRate);
    this.speechStart = this.t(); this.awaitReply = false;
    this.rec('speech_start', { text, ms: Math.round(pcm.length / (this.inRate * 2) * 1000) });
    this.queue.push(pcm);
    await this.until((e) => e.kind === 'speech_end', 60000);
  }
  /** Agent idle: its simulated playback ended and no audio for 1.5 s. */
  async idle(maxMs = 45000) {
    const end = Date.now() + maxMs;
    while (Date.now() < end && !this.closed) {
      const now = this.t();
      if (!this.awaitReply && now > this.playEnd + 800 && now - this.lastAudioAt > 1500) return true;
      await sleep(200);
    }
    return false;
  }
  async close() {
    if (this.savedTo) return this.savedTo;
    this.ws?.close(); clearInterval(this.mic);
    const file = new URL('run-' + this.name + '-' + new Date().toISOString().replace(/[:.]/g, '-') + '.jsonl', OUT);
    this.savedTo = file.pathname;
    await writeFile(file, this.events.map((e) => JSON.stringify(e)).join('\n') + '\n');
    return file.pathname;
  }
}

// max_duration_seconds (1800) is set on the agent by setup-agent.mjs, not here.
const override = (prompt, first) => ({
  agent: { prompt: { prompt, llm: LLM }, first_message: first, language: lang },
});
const stats = (xs) => {
  if (!xs.length) return 'n=0';
  const s = [...xs].sort((a, b) => a - b);
  return 'median ' + s[Math.floor(s.length / 2)] + ' ms, min ' + s[0] + ', max ' + s.at(-1) + ', n=' + s.length;
};
// Each line is saved at once: a later failure does not lose paid runs.
const report = async (line) => {
  console.log(line);
  await appendFile(new URL('results.md', OUT), '- ' + new Date().toISOString() + ' ' + line + '\n');
};
// Ctrl-C or a crash still writes the event log of the open conversation.
let current = null;
const track = (c) => (current = c);
process.on('SIGINT', async () => { if (current) console.log('log', await current.close()); process.exit(130); });
process.on('unhandledRejection', async (e) => { console.error(e); if (current) console.log('log', await current.close()); process.exit(1); });

// ---------- scenarios ----------
if (scenario === 'latency') {
  const c = track(new Call('latency-' + lang, override(T.teacher, T.first)));
  await c.open(); await c.idle();
  for (const text of T.turns.slice(0, Number(opt('turns', 4)))) { await c.say(text); await c.idle(); }
  await report('latency ' + lang + ' (' + LLM + '): end of speech -> first agent audio: ' + stats(c.lat) + '; log ' + await c.close());
}

if (scenario === 'bargein') {
  const c = track(new Call('bargein-' + lang, override(T.teacher.replace(/Rispondi.*|Answer.*/, ''), T.first)));
  await c.open(); await c.idle();
  await clip(T.long, c.inRate); await clip(T.interrupt, c.inRate); // cached before timing
  const rows = [];
  for (let i = 0; i < Number(opt('reps', 2)); i++) {
    await c.say(T.long);
    const first = await c.until((e) => e.kind === 'first_audio', 20000);
    if (!first) { rows.push('rep ' + i + ': no reply'); continue; }
    await sleep(2500); // let the agent talk for a while
    const playingFor = c.playEnd - c.t();
    const latBefore = c.lat.length; const staleBefore = c.staleAudio;
    const spoken = c.say(T.interrupt);
    const intr = await c.until((e) => e.kind === 'interruption', 15000);
    await spoken; await c.idle();
    const reply = c.lat.length > latBefore ? c.lat.at(-1) + '' : 'none';
    rows.push('rep ' + i + ': agent had ' + Math.round(playingFor) + ' ms of audio still queued; ' +
      (intr ? 'interruption event ' + intr.since_speech_start_ms + ' ms after the learner started' : 'NO interruption event') +
      '; stale audio chunks after it: ' + (c.staleAudio - staleBefore) + '; reply to the interruption ' + reply + ' ms after the learner stopped');
  }
  await report('barge-in ' + lang + ' (' + LLM + '):\n  ' + rows.join('\n  ') + '\n  log ' + await c.close());
}

if (scenario === 'toolwait') {
  const tool = opt('tool', 'start_exercise_wait');
  for (const wait of waits) {
    const c = track(new Call('toolwait-' + tool + '-' + wait, override(T.toolPrompt(tool), T.toolFirst)));
    await c.open(); await c.idle(); await c.say(T.ready);
    const call = await c.until((e) => e.kind === 'tool_call', 30000);
    if (!call) { await report('toolwait ' + tool + ' ' + wait + ' s: the agent did not call the tool; log ' + await c.close()); continue; }
    if (call.tool_name !== tool) { await report('toolwait ' + tool + ' ' + wait + ' s: INVALID, the agent called ' + call.tool_name + '; log ' + await c.close()); continue; }
    const tCall = call.t; const spokeBefore = c.agentText.length;
    while (c.t() - tCall < wait * 1000 && !c.closed) await sleep(250);
    const during = c.events.filter((e) => e.t > tCall && ['agent', 'first_audio', 'other', 'interruption'].includes(e.kind)).map((e) => e.kind + (e.text ? ':' + e.text : e.type ? ':' + e.type : ''));
    let outcome;
    if (c.closed) outcome = 'CALL CLOSED after ' + ((c.events.find((e) => e.kind === 'closed').t - tCall) / 1000).toFixed(1) + ' s (code ' + c.closed.code + ' ' + c.closed.reason + ')';
    else {
      const sent = c.t();
      c.send({ type: 'client_tool_result', tool_call_id: call.tool_call_id, result: JSON.stringify({ block_id: 'ex1', outcome: 'correct' }), is_error: false });
      const spoke = await c.until((e) => e.kind === 'agent' && e.t > sent, 25000);
      await c.idle(20000);
      const other = c.events.filter((e) => e.t > sent && e.kind === 'other').map((e) => e.type);
      outcome = (during.length ? 'NOTE the agent acted during the wait (timeout?), so the text below may answer that and not the result; ' : '') +
        (spoke ? 'agent replied ' + (spoke.t - sent) + ' ms after the result: "' + spoke.text + '"' : 'agent said nothing within 25 s of the result') +
        (other.length ? '; server events after the result: ' + other.join(',') : '');
    }
    await report('toolwait ' + tool + ' ' + wait + ' s: ' + outcome + '; events during the wait: ' + (during.join(' | ') || 'none') + '; log ' + await c.close());
  }
}

if (scenario === 'resume') {
  const via = opt('via', 'contextual'); const after = Number(opt('after', 30));
  const c = track(new Call('resume-' + via + '-' + lang, override(T.toolPrompt('start_exercise_now'), T.toolFirst)));
  await c.open(); await c.idle(); await c.say(T.ready);
  const call = await c.until((e) => e.kind === 'tool_call', 30000);
  if (!call) await report('resume ' + via + ': the agent did not call the tool; log ' + await c.close());
  else if (call.tool_name !== 'start_exercise_now') await report('resume ' + via + ': INVALID, the agent called ' + call.tool_name + '; log ' + await c.close());
  else {
    c.send({ type: 'client_tool_result', tool_call_id: call.tool_call_id, result: 'The exercise is on screen. Stay silent: the outcome arrives as a message starting with [exercise_result].', is_error: false });
    const tRet = c.t();
    while (c.t() - tRet < after * 1000 && !c.closed) await sleep(250);
    const during = c.events.filter((e) => e.t > tRet && e.kind === 'agent').map((e) => e.text);
    const sent = c.t();
    c.send(via === 'user_message' ? { type: 'user_message', text: RESULT } : { type: 'contextual_update', text: RESULT });
    const spoke = await c.until((e) => e.kind === 'agent' && e.t > sent, 25000);
    await c.idle(30000);
    const after2 = c.events.filter((e) => e.t > sent && e.kind === 'agent').map((e) => e.text);
    await report('resume via ' + via + ' ' + lang + ' after ' + after + ' s: agent spoke during the wait: ' + (during.length ? JSON.stringify(during) : 'no') +
      '; after the message: ' + (spoke ? (spoke.t - sent) + ' ms to first words, said ' + JSON.stringify(after2) : 'SILENT for 25 s') + '; log ' + await c.close());
  }
}

process.exit(0);
