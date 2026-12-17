import { Worker } from 'node:worker_threads';

const TIMEOUT_MS = 10_000;

/**
 * A lazily started worker thread with request/response matching and a timeout.
 * A hung request (for example a catastrophic user regex) kills the worker; the next
 * request starts a fresh one.
 */
export class Runner {
  #url;
  #worker = null;
  #pending = new Map();
  #nextId = 0;

  constructor(url) {
    this.#url = url;
  }

  run(kind, payload) {
    const worker = this.#ensure();
    const id = ++this.#nextId;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(
        () => this.#reset(new Error(`timed out after ${TIMEOUT_MS} ms`)),
        TIMEOUT_MS,
      );
      this.#pending.set(id, { resolve, reject, timer });
      worker.postMessage({ id, kind, payload });
    });
  }

  #ensure() {
    if (this.#worker) return this.#worker;
    const worker = new Worker(this.#url);
    worker.on('message', ({ id, ok, data, error }) => {
      const entry = this.#pending.get(id);
      if (!entry) return;
      this.#pending.delete(id);
      clearTimeout(entry.timer);
      if (ok) entry.resolve(data);
      else entry.reject(new Error(error));
    });
    worker.on('error', (error) => this.#reset(error));
    worker.on('exit', () => {
      if (this.#worker === worker) this.#reset(new Error('worker exited'));
    });
    this.#worker = worker;
    return worker;
  }

  #reset(error) {
    const worker = this.#worker;
    this.#worker = null;
    void worker?.terminate();
    for (const entry of this.#pending.values()) {
      clearTimeout(entry.timer);
      entry.reject(error);
    }
    this.#pending.clear();
  }
}
