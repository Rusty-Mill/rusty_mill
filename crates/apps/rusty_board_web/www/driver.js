// The rung and the read pump, free of the DOM so a test can drive them.
//
// One rung is live at a time (`be`). Two rules keep the switch from WebGPU to
// the CPU canvas safe: it happens once (`be` is empty until the new rung is
// ready, so no key, poll or paint can start a second one), and a read belongs
// to the rung that asked for it (an answer that comes back after a switch is
// dropped, never handed to the new host, whose reads count from 1 again).
export function makeDriver({ gpuRung, cpuRung, call, errorText, swapCanvas, label, ready, fail, warn, shown = () => {} }) {
  let be = null;

  async function choose() {
    try {
      be = await gpuRung();
    } catch (e) {
      warn("WebGPU rung unavailable:", e);
      swapCanvas();
      be = await cpuRung();
    }
    label(be.name);
  }

  // The GPU went away mid-session: carry on with the CPU rung, once.
  async function fallBack(e) {
    warn("WebGPU rung failed, using the CPU canvas:", e);
    be = null;
    swapCanvas();
    let next;
    try {
      next = await cpuRung();
    } catch (cause) {
      // No rung is left: say so, and stay without one (reads from the lost
      // rung are still dropped).
      fail(cause);
      return;
    }
    be = next;
    label(next.name);
    ready(next);
  }

  function paint() {
    const mine = be;
    if (!mine) return;
    try {
      mine.frame();
      if (mine.mirror) shown(mine.mirror());
    } catch (e) {
      if (mine.name !== "WebGPU") throw e;
      fallBack(e).catch(fail);
    }
  }

  async function pump() {
    const mine = be;
    if (!mine || mine.pumping) return;
    mine.pumping = true;
    try {
      for (let ask = mine.ask(); ask; ask = mine.ask()) {
        let ok, body;
        try {
          const r = await call(ask.op, ask.args || undefined);
          ok = r.ok;
          body = r.ok ? r.text : errorText(r.text, r.statusText);
        } catch (e) {
          ok = false;
          body = String(e.message || e);
        }
        if (mine !== be) return;
        mine.reply(ask.seq, ok, body);
      }
    } finally {
      mine.pumping = false;
    }
    if (mine === be) paint();
  }

  return {
    choose,
    paint,
    pump,
    /** Run `fn` on the live rung, if there is one (none during a switch). */
    use(fn) {
      if (be) fn(be);
    },
    get rung() {
      return be && be.name;
    },
  };
}
