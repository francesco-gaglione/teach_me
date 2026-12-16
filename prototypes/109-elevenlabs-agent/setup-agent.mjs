// Creates the three client tools and the prototype agent in the ElevenLabs
// account. Dry run by default (prints the bodies); --apply creates them.
//   node setup-agent.mjs --list-voices
//   ELEVENLABS_VOICE_ID=... node setup-agent.mjs --apply
//   node setup-agent.mjs --delete <agent_id>   (removes the agent and its tools)
import { xi, LLM } from './lib.mjs';

const args = new Set(process.argv.slice(2));

if (args.has('--delete')) {
  const id = process.argv[process.argv.indexOf('--delete') + 1];
  if (!id) { console.error('--delete <agent_id>'); process.exit(2); }
  const agent = await xi(`/v1/convai/agents/${id}`);
  await xi(`/v1/convai/agents/${id}`, { method: 'DELETE', raw: true });
  console.log('agent deleted', id);
  for (const t of agent.conversation_config?.agent?.prompt?.tool_ids ?? []) {
    await xi(`/v1/convai/tools/${t}`, { method: 'DELETE', raw: true });
    console.log('tool deleted', t);
  }
  process.exit(0);
}

if (args.has('--list-voices')) {
  const { voices } = await xi('/v2/voices?page_size=100');
  for (const v of voices) console.log(v.voice_id, '|', v.name, '|', JSON.stringify(v.labels ?? {}));
  process.exit(0);
}

const blockParam = {
  type: 'object',
  properties: { block_id: { type: 'string', description: 'id of the lesson block' } },
  required: ['block_id'],
};

const tools = [
  {
    // Waits for the exercise outcome inside the tool call (no limit).
    type: 'client', name: 'start_exercise_wait',
    description: 'Show the exercise to the learner and wait until they finish it. Returns the outcome.',
    expects_response: true, response_timeout_secs: -1, parameters: blockParam,
  },
  {
    // Same, with the largest finite timeout.
    type: 'client', name: 'start_exercise_capped',
    description: 'Show the exercise to the learner and wait until they finish it. Returns the outcome.',
    expects_response: true, response_timeout_secs: 120, parameters: blockParam,
  },
  {
    // Returns at once; the outcome arrives later as a message.
    type: 'client', name: 'start_exercise_now',
    description: 'Show the exercise to the learner. Returns at once; the outcome arrives later as a message.',
    expects_response: true, response_timeout_secs: 20, parameters: blockParam,
  },
];

const voiceId = process.env.ELEVENLABS_VOICE_ID;

function agentBody(toolIds) {
  return {
    name: 'teach_me prototype #109',
    conversation_config: {
      agent: {
        first_message: 'Ciao! Sono pronto.',
        language: 'it',
        prompt: { prompt: 'You are a teacher. Keep replies short.', llm: LLM, tool_ids: toolIds },
      },
      tts: { model_id: 'eleven_flash_v2_5', ...(voiceId ? { voice_id: voiceId } : {}) },
      conversation: { max_duration_seconds: 1800 },
    },
    platform_settings: {
      overrides: {
        conversation_config_override: {
          agent: { language: true, first_message: true, prompt: { prompt: true, llm: true } },
          tts: { voice_id: true },
        },
      },
    },
  };
}

if (!args.has('--apply')) {
  console.log('DRY RUN. Tools:', JSON.stringify(tools, null, 2));
  console.log('Agent:', JSON.stringify(agentBody(['<tool ids>']), null, 2));
  console.log('Re-run with --apply to create them (no cost until a conversation starts).');
  process.exit(0);
}
if (!voiceId) {
  console.error('Set ELEVENLABS_VOICE_ID (an Italian-capable voice; see --list-voices).');
  process.exit(2);
}

const toolIds = [];
for (const tool_config of tools) {
  const created = await xi('/v1/convai/tools', { method: 'POST', body: { tool_config } });
  console.log('tool', tool_config.name, '->', created.id);
  toolIds.push(created.id);
}
let agent;
try {
  agent = await xi('/v1/convai/agents/create', { method: 'POST', body: agentBody(toolIds) });
} catch (e) {
  // No orphan tools in the account when the agent cannot be created.
  for (const t of toolIds) await xi(`/v1/convai/tools/${t}`, { method: 'DELETE', raw: true }).catch(() => {});
  throw e;
}
console.log('\nAgent created. Export it before running server.mjs or harness.mjs:');
console.log(`export TEACH_ME_ELEVENLABS_AGENT_ID=${agent.agent_id}`);
