// Deterministic test of the rung switch and the read pump (www/driver.js):
// no browser, no wasm. Run: node tests/driver_test.mjs
import assert from "node:assert/strict";
import { makeDriver } from "../www/driver.js";

const deferred = () => {
  let resolve, reject;
  const promise = new Promise((res, rej) => { resolve = res; reject = rej; });
  return { promise, resolve, reject };
};

// A rung that records what it is told. `asks` is its queue of reads.
function rung(name, { asks = [], frame = () => {} } = {}) {
  return { name, asks: [...asks], replies: [], starts: 0, frame, start() { this.starts++; },
    ask() { return this.asks.shift() ?? null; },
    reply(seq, ok, body) { this.replies.push([seq, ok, body]); } };
}

function setup({ gpu, cpuInit }) {
  const log = { swaps: 0, cpuCalls: 0, labels: [], ready: [], failed: [], pending: [] };
  const driver = makeDriver({
    gpuRung: async () => { if (!gpu) throw new Error("no WebGPU"); return gpu; },
    cpuRung: () => { log.cpuCalls++; return cpuInit.promise; },
    // Each read stays out until the test answers it.
    call: (op) => { const d = deferred(); log.pending.push({ op, d }); return d.promise; },
    errorText: (text, fallback) => fallback,
    swapCanvas: () => { log.swaps++; },
    label: (name) => log.labels.push(name),
    ready: (next) => log.ready.push(next),
    fail: (cause) => log.failed.push(cause),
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

// Two reads get a 401 while the token form is open: one form, one submission.
// The retired rung's read must not take the form from the live rung's.
{
  const { makeAuth } = await import("../www/auth.js");
  const gpu = rung("WebGPU", { asks: [{ seq: 1, op: "board_projects" }] });
  const cpu = rung("CPU canvas", { asks: [{ seq: 1, op: "board_projects" }] });
  const cpuInit = deferred();
  const sends = [];
  const forms = [];
  const call = makeAuth({
    // Each request stays out until the test answers it.
    send: (op, args, token) => { const d = deferred(); sends.push({ token, d }); return d.promise; },
    askToken: (why) => { const d = deferred(); forms.push(d); return d.promise; },
    saveToken: () => {},
    initial: null,
  });
  const driver = makeDriver({
    gpuRung: async () => gpu,
    cpuRung: () => cpuInit.promise,
    call,
    errorText: (text, fallback) => fallback,
    swapCanvas: () => {},
    label: () => {},
    ready: () => {},
    fail: () => assert.fail("no failure expected"),
    warn: () => {},
  });
  await driver.choose();
  const oldPump = driver.pump();
  gpu.frame = lost;
  driver.paint();
  cpuInit.resolve(cpu);
  await cpuInit.promise;
  await Promise.resolve();
  const newPump = driver.pump();
  assert.equal(sends.length, 2, "both rungs' reads are out");
  sends[1].d.resolve({ status: 401, ok: false, text: "" });
  await Promise.resolve();
  assert.equal(forms.length, 1, "the live rung's 401 opens the form");
  sends[0].d.resolve({ status: 401, ok: false, text: "" });
  await Promise.resolve();
  assert.equal(forms.length, 1, "the retired rung's 401 joins the open form, it does not open another");
  forms[0].resolve("T");
  await new Promise((r) => setTimeout(r, 0));
  assert.equal(sends.length, 4, "both reads retry once, with the new token");
  assert.deepEqual(sends.slice(2).map((s) => s.token), ["T", "T"]);
  // The CPU rung's read opened the form, so it retries first.
  sends[2].d.resolve({ status: 200, ok: true, text: "new" });
  sends[3].d.resolve({ status: 200, ok: true, text: "old" });
  await Promise.all([oldPump, newPump]);
  assert.deepEqual(cpu.replies, [[1, true, "new"]], "the live read finishes after one submission");
  assert.deepEqual(gpu.replies, [], "the retired read never reaches a host");
}

// The CPU rung cannot start after the GPU was lost: a visible failure, no rung,
// no second attempt, and a read still out is dropped.
{
  const gpu = rung("WebGPU", { asks: [{ seq: 1, op: "board_projects" }] });
  const cpuInit = deferred();
  const { driver, log } = setup({ gpu, cpuInit });
  await driver.choose();
  const oldPump = driver.pump();
  gpu.frame = lost;
  driver.paint();
  driver.paint();
  const cause = new Error("rusty_board_web.wasm: 404");
  cpuInit.promise.catch(() => {});
  cpuInit.reject(cause);
  await new Promise((r) => setTimeout(r, 0));
  assert.deepEqual(log.failed, [cause], "the failure is shown once, with its cause");
  assert.equal(log.cpuCalls, 1, "no second attempt");
  assert.equal(driver.rung, null, "no rung is live");
  assert.deepEqual(log.labels, ["WebGPU"], "the label is not left claiming a rung it did not start");
  driver.paint();
  driver.use(() => assert.fail("nothing runs without a rung"));
  assert.equal(await driver.pump(), undefined);
  log.pending[0].d.resolve({ ok: true, text: "late" });
  await oldPump;
  assert.deepEqual(gpu.replies, [], "the lost rung's read is dropped");
  assert.equal(log.failed.length, 1);
}

console.log("driver ok");
