const filters = document.querySelector("#filters");
const query = document.querySelector("#query");
const pack = document.querySelector("#pack");
const category = document.querySelector("#category");
const tag = document.querySelector("#tag");
const show = document.querySelector("#show");
const controls = [query, pack, category, tag, show];
const rules = [...document.querySelectorAll(".rule")].map(rule => ({
  rule,
  tags: JSON.parse(rule.dataset.tags),
  example: rule.querySelector(".example"),
  fix: rule.querySelector(".fix"),
  text: (rule.dataset.pack + " " + rule.textContent).toLowerCase(),
}));

function filterRules() {
  const words = query.value.toLowerCase().trim().split(/\s+/);
  let visible = 0;
  for (const {rule, tags, text, example, fix} of rules) {
    rule.hidden = (pack.value && pack.value !== rule.dataset.pack) ||
      (category.value && category.value !== rule.dataset.category) ||
      (tag.value && !tags.includes(tag.value)) ||
      (show.value === "example" && !example) ||
      (show.value === "fix" && !fix) ||
      !words.every(word => text.includes(word));
    if (!rule.hidden) visible++;
  }
  const params = new URLSearchParams();
  for (const {id, value} of controls) {
    if (value) params.set(id, value);
  }
  document.querySelector("#share").href = params.size ? `#rules?${params}` : "#rules";
  document.querySelector("#count").textContent = visible
    ? visible + " of " + rules.length + " rules"
    : "No matches. Try another term or reset the filters.";
}

function editFilters() {
  filterRules();
  // Retire stale links without adding history entries or publishing typed text.
  // A second click on the same hidden rule would not fire hashchange.
  const target = document.getElementById(location.hash.slice(1));
  if (location.hash.startsWith("#rules?") || target?.hidden) {
    history.replaceState(history.state, "", "#rules");
  }
}

function revealTarget() {
  if (location.hash.startsWith("#rules?")) {
    const params = new URLSearchParams(location.hash.slice("#rules?".length));
    for (const control of controls) control.value = params.get(control.id) || "";
    filterRules();
    document.querySelector("#rules").scrollIntoView();
    return;
  }
  const target = document.getElementById(location.hash.slice(1));
  if (target?.matches("details")) {
    if (target.hidden) filters.reset();
    target.open = true;
    target.scrollIntoView();
  }
}

filters.hidden = false;
filters.addEventListener("input", editFilters);
filters.addEventListener("submit", event => event.preventDefault());
filters.addEventListener("reset", () => {
  // The reset event fires before the browser restores the defaults.
  for (const control of controls) control.value = "";
  editFilters();
});
window.addEventListener("hashchange", revealTarget);
filterRules();
revealTarget();
