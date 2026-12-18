// Deterministic test of the rung switch and the read pump (www/driver.js):
// no browser, no wasm. Run: node tests/driver_test.mjs
import assert from "node:assert/strict";
import { makeDriver } from "../www/driver.js";

const deferred = () => {
  let resolve;
  const promise = new Promise((r) => { resolve = r; });
  return { promise, resolve };
};

// A rung that records what it is told. `asks` is its queue of reads.
function rung(name, { asks = [], frame = () => {} } = {}) {
  return { name, asks: [...asks], replies: [], starts: 0, frame, start() { this.starts++; },
    ask() { return this.asks.shift() ?? null; },
    reply(seq, ok, body) { this.replies.push([seq, ok, body]); } };
}

function setup({ gpu, cpuInit }) {
  const log = { swaps: 0, cpuCalls: 0, labels: [], ready: [], pending: [] };
  const driver = makeDriver({
    gpuRung: async () => { if (!gpu) throw new Error("no WebGPU"); return gpu; },
    cpuRung: () => { log.cpuCalls++; return cpuInit.promise; },
    // Each read stays out until the test answers it.
    call: (op) => { const d = deferred(); log.pending.push({ op, d }); return d.promise; },
    errorText: (text, fallback) => fallback,
    swapCanvas: () => { log.swaps++; },
    label: (name) => log.labels.push(name),
    ready: (next) => log.ready.push(next),
    warn: () => {},
  });
  return { driver, log };
}

const lost = () => { throw new Error("the GPU device was lost"); };

// Two paint errors and a key while the CPU rung is still starting: one switch.
{
  const gpu = rung("WebGPU", { frame: lost });
  const cpu = rung("CPU canvas");
  const cpuInit = deferred();
  const { driver, log } = setup({ gpu, cpuInit });
  await driver.choose();
  driver.paint();
  driver.paint();
  driver.use(() => assert.fail("no rung is live during the switch"));
  driver.paint();
  assert.equal(log.cpuCalls, 1, "the CPU rung starts once");
  assert.equal(log.swaps, 1, "the canvas is replaced once");
  assert.equal(driver.rung, null);
  cpuInit.resolve(cpu);
  await cpuInit.promise;
  await Promise.resolve();
  assert.equal(driver.rung, "CPU canvas");
  assert.deepEqual(log.ready, [cpu], "the new rung is started once");
  assert.deepEqual(log.labels, ["WebGPU", "CPU canvas"]);
}

// A read still out on the old rung when it is replaced is dropped: the new
// host counts its reads from 1 again, so the answer must not reach it.
{
  const gpu = rung("WebGPU", { asks: [{ seq: 1, op: "board_projects" }] });
  const cpu = rung("CPU canvas", { asks: [{ seq: 1, op: "board_projects" }] });
  const cpuInit = deferred();
  const { driver, log } = setup({ gpu, cpuInit });
  await driver.choose();
  const oldPump = driver.pump();
  assert.equal(log.pending.length, 1, "the old rung's read is out");
  gpu.frame = lost;
  driver.paint();
  cpuInit.resolve(cpu);
  await cpuInit.promise;
  await Promise.resolve();
  const newPump = driver.pump();
  assert.equal(log.pending.length, 2, "the new rung asks for its own read, not blocked by the old one");
  log.pending[0].d.resolve({ ok: true, text: "old answer" });
  await oldPump;
  assert.deepEqual(cpu.replies, [], "the old answer is not handed to the new host");
  assert.deepEqual(gpu.replies, [], "nor to the lost one");
  log.pending[1].d.resolve({ ok: true, text: "new answer" });
  await newPump;
  assert.deepEqual(cpu.replies, [[1, true, "new answer"]]);
}

// A failed read is answered as a failure on the rung that asked.
{
  const cpu = rung("CPU canvas", { asks: [{ seq: 7, op: "board_list" }] });
  const { driver, log } = setup({ gpu: null, cpuInit: { promise: Promise.resolve(cpu) } });
  await driver.choose();
  const pumped = driver.pump();
  log.pending[0].d.resolve({ ok: false, statusText: "Bad Gateway", text: "" });
  await pumped;
  assert.deepEqual(cpu.replies, [[7, false, "Bad Gateway"]]);
}

console.log("driver ok");
