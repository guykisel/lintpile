function example(work) {
  // ruleid: smells/js-debugger
  debugger;
  // ok: smells/js-debugger
  const data = { debugger: "debugger;" };
  // ok: smells/js-debugger
  data.debugger;
  // ok: smells/js-debugger
  // debugger;
  // ruleid: smells/js-empty-catch
  try { work(); } catch (err) {}
  // ok: smells/js-empty-catch
  try { work(); } catch (err) { throw err; }
  // ok: smells/js-empty-catch
  try { work(); } catch (err) { /* Optional cleanup can fail. */ }
  // ruleid: smells/js-console-log
  console.log("temporary");
  // ok: smells/js-console-log
  work(console.log);
}

function localLogger(logger) {
  const console = logger;
  // ok: smells/js-console-log
  console.log("application event");
}
