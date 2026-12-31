const filters = document.querySelector("#filters");
const query = document.querySelector("#query");
const pack = document.querySelector("#pack");
const category = document.querySelector("#category");
const tag = document.querySelector("#tag");
const rules = [...document.querySelectorAll(".rule")].map(rule => ({
  rule,
  tags: JSON.parse(rule.dataset.tags),
  text: (rule.dataset.pack + " " + rule.textContent).toLowerCase(),
}));

function filterRules() {
  const words = query.value.toLowerCase().trim().split(/\s+/);
  let visible = 0;
  for (const {rule, tags, text} of rules) {
    rule.hidden = (pack.value && pack.value !== rule.dataset.pack) ||
      (category.value && category.value !== rule.dataset.category) ||
      (tag.value && !tags.includes(tag.value)) ||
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
  // The reset event fires before the browser restores the defaults.
  for (const control of [query, pack, category, tag]) control.value = "";
  filterRules();
});
window.addEventListener("hashchange", revealTarget);
filterRules();
revealTarget();
