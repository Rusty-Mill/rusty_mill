// Runs one wasm32-wasip1 test binary under Node's built-in WASI, as cargo's
// target runner: `node wasi_run.mjs <test.wasm> [test args]`. Exits with the
// test harness's status, so a failing golden fails the job.
import { WASI } from 'node:wasi';
import { readFile } from 'node:fs/promises';

const [file, ...args] = process.argv.slice(2);
const wasi = new WASI({ version: 'preview1', args: [file, ...args], returnOnExit: true });
const { instance } = await WebAssembly.instantiate(await readFile(file), wasi.getImportObject());
process.exit(wasi.start(instance));
