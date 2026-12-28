function run(fn: () => void) {
  try {
    fn();
  // ruleid: smells/ts-empty-catch
  } catch (err) {}
  // ruleid: smells/ts-empty-catch
  try { fn(); } catch (err) { ; }
  // ruleid: smells/ts-empty-catch
  try { fn(); } catch (err) {
    ; ;
  }
  // ok: smells/ts-empty-catch
  try { fn(); } catch (err) { ; throw err; }
  // ok: smells/ts-empty-catch
  try { fn(); } catch (err) { /* Optional cleanup. */ ; }

  try {
    fn();
  // ok: smells/ts-empty-catch
  } catch (err) {
    throw err;
  }

  // ok: smells/ts-empty-catch
  try { fn(); } catch (err) { /* Optional cleanup can fail. */ }

  // ruleid: smells/ts-console-log
  console.log("debug");

  // ok: smells/ts-console-log
  console.warn("keep");

  // ok: smells/ts-console-log
  logger.log("keep");

  // ruleid: smells/ts-debugger
  debugger;

  // ruleid: smells/ts-debugger
  if (fn) debugger; else fn();
  // ok: smells/ts-debugger
  const res = 10;
  // ruleid: smells/ts-tautological-assert
  expect (res).toBe(res);
  // ruleid: smells/ts-tautological-assert
  expect(res).toBe(res);
  // ok: smells/ts-tautological-assert
  expect(res).toBe(10);
  // ruleid: smells/ts-tautological-assert
  expect(true).toBe(true);
  // ruleid: smells/ts-tautological-assert
  expect(res).toEqual(res);
  // ruleid: smells/ts-tautological-assert
  expect(42).toEqual(42);
  // ok: smells/ts-tautological-assert
  expect(cache.get()).toBe(cache.get());
  // ok: smells/ts-tautological-assert
  expect(next()).toEqual(next());
  // ok: smells/ts-tautological-assert
  expect(obj.value).toBe(obj.value);
  // ok: smells/ts-tautological-assert
  expect(items[0]).toBe(items[0]);
  // ok: smells/ts-tautological-assert
  expect(a).toBe(b);
}

function custom(console: Logger) {
  // ok: smells/ts-console-log
  console.log("local");
  return () => {
    // ok: smells/ts-console-log
    console.log("captured");
  };
}

const logWith = (console: Logger) => {
  // ok: smells/ts-console-log
  console.log("arrow");
};
function nested() {
  {
    const console = makeLogger();
    // ok: smells/ts-console-log
    console.log("block");
  }
  // ruleid: smells/ts-console-log
  console.log("global");
}
// ok: smells/ts-console-log
const single = console => console.log("own");
function supplied(console = makeLogger()) {
  // ok: smells/ts-console-log
  console.log("own");
}

function defaults(logger = console) {
  // ruleid: smells/ts-console-log
  console.log("global");
}

// ruleid: smells/ts-console-log
console.log /*gap*/ <string>(value);
// ok: smells/ts-console-log
console.log`tag`;
// ruleid: smells/ts-tautological-assert
expect<number>(n).toEqual /*gap*/ (n);
// ok: smells/ts-tautological-assert
expect(n).toBe /*gap*/ (n, extra);
