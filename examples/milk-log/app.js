// A sample circle app (ADR-0058): each save is one record in the circle, a
// sentence a person can read with the numbers beside it. Everything another
// device wrote is put on the page with textContent, never as HTML.
"use strict";

const by = (id) => document.getElementById(id);

function show(records) {
  const list = by("list");
  // Not replaceChildren: the web view of an older phone does not have it.
  list.textContent = "";
  let litres = 0;
  const today = new Date().toDateString();
  for (const r of records) {
    let data = null;
    try { data = JSON.parse(r.data); } catch (e) { /* a record without numbers */ }
    if (data && Number.isFinite(data.litres) && new Date(r.ms).toDateString() === today) {
      litres += data.litres;
    }
    const item = document.createElement("li");
    item.textContent = r.text;
    const from = document.createElement("small");
    from.textContent = (r.mine ? "This phone" : r.author_name) + ", " + new Date(r.ms).toLocaleString();
    item.append(from);
    list.append(item);
  }
  by("total").textContent = "Today: " + litres + " litres";
}

async function refresh() {
  show((await window.kibiina.list({ kind: "milk" })).records);
}

async function start() {
  if (!window.kibiina) throw new Error("not opened inside Kibiina");
  const me = await window.kibiina.me();
  by("who").textContent = me.device_name;
  by("add").hidden = me.role === "reader";
  await refresh();
  window.kibiinaStarted();
  // Reading this device's own records costs no data.
  setInterval(() => refresh().catch(() => {}), 5000);
}

by("add").addEventListener("submit", async (event) => {
  event.preventDefault();
  const cow = by("cow").value.trim();
  const litres = Number(by("litres").value.replace(",", "."));
  if (!cow || !(litres >= 0 && litres < 100)) {
    by("said").textContent = "Give the cow and a number of litres.";
    return;
  }
  try {
    await window.kibiina.add({
      kind: "milk",
      text: "Cow " + cow + ": " + litres + " litres",
      data: JSON.stringify({ cow, litres }),
    });
    by("litres").value = "";
    by("said").textContent = "Saved.";
    await refresh();
  } catch (e) {
    by("said").textContent = e.code === "role.not_allowed"
      ? "This phone may not add records."
      : "Not saved. Open the app from Kibiina again.";
  }
});

start().catch((e) => {
  // app.closed: this page was not opened by Kibiina, or has been closed since.
  by("who").textContent = !window.kibiina || e.code === "app.closed"
    ? "Open this app from inside Kibiina."
    : "Something went wrong. Close this and open the app again.";
});
