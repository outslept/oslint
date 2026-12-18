import { Runner } from './runner.mjs';

const MAX_BODY_BYTES = 1_000_000;
const KINDS = ['parse', 'stylelint', 'oxstyle'];

function readBody(req) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let size = 0;
    req.on('data', (chunk) => {
      size += chunk.length;
      if (size > MAX_BODY_BYTES) {
        reject(new Error('request body is too large'));
        req.destroy();
        return;
      }
      chunks.push(chunk);
    });
    req.on('end', () => resolve(Buffer.concat(chunks).toString('utf8')));
    req.on('error', reject);
  });
}

/** Vite plugin that serves `/api/{parse,stylelint,oxstyle}`. One worker thread per kind. */
export function apiPlugin() {
  const workerUrl = new URL('./worker.mjs', import.meta.url);
  const runners = Object.fromEntries(KINDS.map((kind) => [kind, new Runner(workerUrl)]));

  return {
    name: 'playground-api',
    configureServer(server) {
      server.middlewares.use('/api', async (req, res) => {
        const kind = (req.url ?? '').split('?')[0].slice(1);
        const send = (body) => {
          res.statusCode = 200;
          res.setHeader('content-type', 'application/json');
          res.end(JSON.stringify(body));
        };
        if (req.method !== 'POST' || !(kind in runners)) {
          res.statusCode = 404;
          res.end('not found');
          return;
        }
        try {
          const payload = JSON.parse(await readBody(req));
          const started = performance.now();
          const data = await runners[kind].run(kind, payload);
          send({ ok: true, data, ms: Math.round(performance.now() - started) });
        } catch (error) {
          send({ ok: false, error: error instanceof Error ? error.message : String(error) });
        }
      });
    },
  };
}
