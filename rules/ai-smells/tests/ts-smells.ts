function run(fn: () => void) {
  try {
    fn();
  // ruleid: smells/ts-empty-catch
  } catch (err) {}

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
}
