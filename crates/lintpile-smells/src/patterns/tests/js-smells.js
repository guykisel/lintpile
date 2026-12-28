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
  // ruleid: smells/js-empty-catch
  try { work(); } catch (err) { ; }
  // ruleid: smells/js-empty-catch
  try { work(); } catch (err) {
    ; ;
  }
  // ok: smells/js-empty-catch
  try { work(); } catch (err) { ; throw err; }
  // ok: smells/js-empty-catch
  try { work(); } catch (err) { /* Optional cleanup. */ ; }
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

function custom(console) {
  // ok: smells/js-console-log
  console.log("local");
  return () => {
    // ok: smells/js-console-log
    console.log("captured");
  };
}

const logWith = (console) => {
  // ok: smells/js-console-log
  console.log("arrow");
};
function nested() {
  {
    const console = makeLogger();
    // ok: smells/js-console-log
    console.log("block");
  }
  // ruleid: smells/js-console-log
  console.log("global");
}
// ok: smells/js-console-log
const single = console => console.log("own");
function supplied(console = makeLogger()) {
  // ok: smells/js-console-log
  console.log("own");
}

function defaults(logger = console) {
  // ruleid: smells/js-console-log
  console.log("global");
}

// ruleid: smells/js-console-log
console.log /*gap*/ ?.(value);
// ok: smells/js-console-log
console.log`tag`;
