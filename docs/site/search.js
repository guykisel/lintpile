const filters = document.querySelector("#filters");
const query = document.querySelector("#query");
const pack = document.querySelector("#pack");
const rules = [...document.querySelectorAll(".rule")];

function filterRules() {
  const words = query.value.toLowerCase().trim().split(/\s+/);
  let visible = 0;
  for (const rule of rules) {
    const text = (rule.dataset.pack + " " + rule.textContent).toLowerCase();
    rule.hidden = (pack.value && pack.value !== rule.dataset.pack) ||
      !words.every(word => text.includes(word));
    if (!rule.hidden) visible++;
  }
  document.querySelector("#count").textContent = visible
    ? visible + " of " + rules.length + " rules"
    : "No matches. Try another term or reset the filters.";
}

function revealTarget() {
  const target = document.getElementById(location.hash.slice(1));
  if (target?.matches("details")) {
    if (target.hidden) filters.reset();
    target.open = true;
    target.scrollIntoView();
  }
}

filters.hidden = false;
filters.addEventListener("input", filterRules);
filters.addEventListener("submit", event => event.preventDefault());
filters.addEventListener("reset", () => {
  query.value = "";
  pack.value = "";
  filterRules();
});
window.addEventListener("hashchange", revealTarget);
filterRules();
revealTarget();
