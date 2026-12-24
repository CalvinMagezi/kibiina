// A sample sealed circle app (ADR-0068): each save is one record in the circle,
// a sentence a person can read with the numbers beside it. It runs where there
// is no page and no network: it says what to show, and Kibiina draws it.
"use strict";

var me = null;
var records = [];

function show() {
  var litres = 0;
  var today = new Date().toDateString();
  var items = records.map(function (r) {
    var data = null;
    try { data = JSON.parse(r.data); } catch (e) { /* a record without numbers */ }
    if (data && Number.isFinite(data.litres) && new Date(r.ms).toDateString() === today) {
      litres += data.litres;
    }
    var who = r.mine ? "This phone" : r.author_name;
    return { text: r.text, note: who + ", " + new Date(r.ms).toLocaleString() };
  });
  var blocks = [
    { type: "title", text: "Milk log" },
    { type: "text", text: me.device_name }
  ];
  if (me.role !== "reader") {
    blocks.push({
      type: "form", id: "add", submit: "Save",
      fields: [
        { id: "cow", label: "Cow", kind: "text", max: 20, required: true },
        { id: "litres", label: "Litres", kind: "number", max: 6, required: true }
      ]
    });
  }
  blocks.push({ type: "text", big: true, text: "Today: " + litres + " litres" });
  blocks.push({ type: "list", items: items });
  kibiina.show(blocks);
}

function refresh() {
  return kibiina.list({ kind: "milk" }).then(function (answer) {
    records = answer.records;
    show();
  });
}

kibiina.on("add", function (values) {
  var cow = String(values.cow || "").trim();
  var litres = Number(String(values.litres || "").replace(",", "."));
  if (!cow || !(litres >= 0 && litres < 100)) {
    kibiina.say("Give the cow and a number of litres.");
    return;
  }
  kibiina.add({
    kind: "milk",
    text: "Cow " + cow + ": " + litres + " litres",
    data: JSON.stringify({ cow: cow, litres: litres })
  }).then(function () {
    kibiina.clear("add", "litres");
    kibiina.say("Saved.");
    return refresh();
  }).catch(function (e) {
    kibiina.say(e.code === "role.not_allowed"
      ? "This phone may not add records."
      : "Not saved. Open the app from Kibiina again.");
  });
});

kibiina.me().then(function (answer) {
  me = answer;
  return refresh();
}).then(function () {
  // Reading this device's own records costs no data.
  setInterval(function () { refresh().catch(function () {}); }, 5000);
});
