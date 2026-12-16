// Token server for the browser page. The page asks /session and gets a
// signed URL (WebSocket) or a conversation token (WebRTC), never the key.
//   node server.mjs   -> http://localhost:8787
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { signedUrl, conversationToken, apiKey, agentId } from './lib.mjs';

apiKey(); agentId(); // fail fast when the environment is incomplete
const PORT = Number(process.env.PORT ?? 8787);
const page = new URL('./public/index.html', import.meta.url);

createServer(async (req, res) => {
  try {
    const url = new URL(req.url, 'http://localhost');
    if (url.pathname === '/') {
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
      return res.end(await readFile(page));
    }
    if (url.pathname === '/session') {
      const kind = url.searchParams.get('kind') === 'webrtc' ? 'webrtc' : 'websocket';
      const body = kind === 'webrtc'
        ? { kind, conversationToken: await conversationToken() }
        : { kind, signedUrl: await signedUrl() };
      res.writeHead(200, { 'content-type': 'application/json', 'cache-control': 'no-store' });
      return res.end(JSON.stringify(body));
    }
    res.writeHead(404).end();
  } catch (e) {
    console.error(e.message);
    // The upstream message is logged here, not echoed to the client.
    res.writeHead(502, { 'content-type': 'application/json' }).end('{"error":"upstream"}');
  }
}).listen(PORT, '127.0.0.1', () => console.log(`http://localhost:${PORT}`));
