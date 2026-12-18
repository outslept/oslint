import { handlers } from './handlers.mjs';

const MAX_BODY_BYTES = 1_000_000;

async function readJson(req) {
  if (req.body !== undefined && req.body !== null) {
    if (typeof req.body === 'string') return JSON.parse(req.body);
    if (Buffer.isBuffer(req.body)) return JSON.parse(req.body.toString('utf8'));
    return req.body;
  }
  const chunks = [];
  let size = 0;
  for await (const chunk of req) {
    size += chunk.length;
    if (size > MAX_BODY_BYTES) throw new Error('request body is too large');
    chunks.push(chunk);
  }
  return JSON.parse(Buffer.concat(chunks).toString('utf8'));
}

export function createApiHandler(kind) {
  return async (req, res) => {
    const send = (body) => {
      res.statusCode = 200;
      res.setHeader('content-type', 'application/json');
      res.end(JSON.stringify(body));
    };
    if (req.method !== 'POST') {
      res.statusCode = 404;
      res.end('not found');
      return;
    }
    try {
      const payload = await readJson(req);
      const started = performance.now();
      const data = await handlers[kind](payload);
      send({ ok: true, data, ms: Math.round(performance.now() - started) });
    } catch (error) {
      send({ ok: false, error: error instanceof Error ? error.message : String(error) });
    }
  };
}
