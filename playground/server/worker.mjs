import { parentPort } from 'node:worker_threads';
import { handlers } from './handlers.mjs';

parentPort.on('message', async ({ id, kind, payload }) => {
  try {
    const data = await handlers[kind](payload);
    parentPort.postMessage({ id, ok: true, data });
  } catch (error) {
    parentPort.postMessage({
      id,
      ok: false,
      error: error instanceof Error ? error.message : String(error),
    });
  }
});
