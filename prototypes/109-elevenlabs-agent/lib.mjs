// Shared helpers for the #109 prototype. The API key is read from the
// environment only and never leaves this process.
export const API = process.env.ELEVENLABS_BASE_URL ?? 'https://api.elevenlabs.io';

export function apiKey() {
  const key = process.env.TEACH_ME_ELEVENLABS_API_KEY ?? process.env.ELEVENLABS_API_KEY;
  if (!key) {
    console.error('Set TEACH_ME_ELEVENLABS_API_KEY (or ELEVENLABS_API_KEY) in the environment.');
    process.exit(2);
  }
  return key;
}

export function agentId() {
  const id = process.env.TEACH_ME_ELEVENLABS_AGENT_ID ?? process.env.ELEVENLABS_AGENT_ID;
  if (!id) {
    console.error('Set TEACH_ME_ELEVENLABS_AGENT_ID: create the agent with setup-agent.mjs first.');
    process.exit(2);
  }
  return id;
}

export async function xi(path, { method = 'GET', body, raw = false } = {}) {
  const res = await fetch(API + path, {
    method,
    headers: { 'xi-api-key': apiKey(), ...(body ? { 'content-type': 'application/json' } : {}) },
    body: body ? JSON.stringify(body) : undefined,
  });
  if (!res.ok) {
    throw new Error(`${method} ${path} -> ${res.status}: ${(await res.text()).slice(0, 500)}`);
  }
  return raw ? Buffer.from(await res.arrayBuffer()) : res.json();
}

/** Signed WebSocket URL: valid for one conversation, carries no API key. */
export async function signedUrl() {
  const { signed_url } = await xi(`/v1/convai/conversation/get-signed-url?agent_id=${encodeURIComponent(agentId())}`);
  return signed_url;
}

/** WebRTC conversation token (what the Android SDK would use). */
export async function conversationToken() {
  const { token } = await xi(`/v1/convai/conversation/token?agent_id=${encodeURIComponent(agentId())}`);
  return token;
}

export const LLM = process.env.PROTO_LLM ?? 'claude-haiku-4-5';
