// The vault's web page. It only reads. All text from the vault is added as text, never as HTML.
"use strict";


const $ = (selector) => document.querySelector(selector);
const main = $("main");
const saved = { get key() { return localStorage.getItem("pdm-key"); } };

/// Each browser signs in as a computer of its own, so that signing out ends only its key.
function browserName() {
  let name = localStorage.getItem("pdm-computer");
  if (!name) {
    // Not randomUUID, which browsers only offer over HTTPS and on the same computer.
    const bytes = crypto.getRandomValues(new Uint8Array(4));
    name = "web-" + Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
    localStorage.setItem("pdm-computer", name);
  }
  return name;
}

class NeedKey extends Error {}

async function request(path) {
  const response = await fetch("/api/v1" + path, { headers: { Authorization: "Bearer " + saved.key } });
  if (response.status === 401) throw new NeedKey();
  if (!response.ok) {
    const reply = await response.json().catch(() => ({}));
    throw new Error(reply.error || "The server answered with status " + response.status);
  }
  return response;
}
const load = async (path) => (await request(path)).json();
const filePath = (name) => "/files/" + encodeURIComponent(name);

function el(tag, options, ...children) {
  const element = Object.assign(document.createElement(tag), options);
  element.append(...children.filter((child) => child !== null && child !== undefined));
  return element;
}
const link = (text, ...parts) =>
  el("a", { href: "#/" + parts.map((part) => encodeURIComponent(part)).join("/") }, text);
const fileLink = (name, version) =>
  version ? link(name, "file", name, version) : link(name, "file", name);
const time = (utc) => new Date(utc).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
const size = (bytes) => bytes < 1024 ? bytes + " B" : bytes < 1048576 ? (bytes / 1024).toFixed(0) + " KB"
  : (bytes / 1048576).toFixed(1) + " MB";

function table(headings, rows, empty) {
  if (!rows.length) return el("p", { className: "quiet" }, empty);
  const head = el("tr", {}, ...headings.map((text) => el("th", { scope: "col" }, text)));
  return el("div", { className: "scroll" }, el("table", {}, el("thead", {}, head), el("tbody", {}, ...rows)));
}
const row = (...cells) => el("tr", {}, ...cells.map((cell) => cell instanceof HTMLTableCellElement ? cell
  : el("td", {}, cell ?? "")));
const fixed = (content) => el("td", { className: "fixed" }, content ?? "");

function stateText(file) {
  return file.state_name + (file.revision === null ? "" : ", rev " + file.revision);
}
function heldBy(file) {
  return file.checkout ? el("span", { className: "held" }, `${file.checkout.user} on ${file.checkout.computer}`) : "";
}
function fileTable(files, empty, showFolder) {
  const rows = files.map((file) => row(fileLink(file.name),
    ...(showFolder ? [file.folder ? link(file.folder, "folder", file.folder) : ""] : []),
    fixed(file.part_number), fixed(stateText(file)), fixed("v" + file.latest_version), heldBy(file)));
  const headings = ["Name", ...(showFolder ? ["Folder"] : []), "Part number", "State", "Version", "Checked out by"];
  return table(headings, rows, empty);
}
function breadcrumbs(folder) {
  const parts = folder ? folder.split("/") : [];
  const links = [link("Vault")];
  parts.forEach((part, i) => links.push(" / ", link(part, "folder", parts.slice(0, i + 1).join("/"))));
  return el("p", { className: "quiet" }, ...links);
}

async function showFolder(folder) {
  const [files, all] = await Promise.all([load("/files"), load("/folders")]);
  const inside = folder ? folder + "/" : "";
  const below = files.filter((file) => folder ? file.folder.startsWith(inside) : file.folder);
  // Including empty ones.
  const folders = all.filter((path) => path.startsWith(inside) && !path.slice(inside.length).includes("/"))
    .map((path) => path.slice(inside.length));
  return [
    breadcrumbs(folder),
    el("h1", {}, folder ? folder.split("/").pop() : "Vault"),
    ...(folders.length ? [el("h2", {}, "Folders"), table(["Name", "Files"], folders.map((name) => {
      const path = inside + name;
      const count = below.filter((file) => file.folder === path || file.folder.startsWith(path + "/")).length;
      return row(link(name, "folder", path), fixed(String(count)));
    }))] : []),
    el("h2", {}, "Files"),
    fileTable(files.filter((file) => file.folder === folder), "No files directly in this folder."),
  ];
}

async function showSearch(text) {
  const files = await load("/files?search=" + encodeURIComponent(text));
  return [el("h1", {}, "Search"), el("p", { className: "quiet" }, `${files.length} found for "${text}"`),
    fileTable(files, "Every word must appear in the name, folder, part number or latest data card.", true)];
}

async function showDeleted() {
  return [el("h1", {}, "Deleted files"),
    el("p", { className: "quiet" }, "Nothing here is lost. Bring a file back with pdm recover NAME."),
    fileTable(await load("/files?deleted=true"), "No deleted files.", true)];
}

async function showLog() {
  const log = await load("/log");
  const rows = log.reverse().slice(0, 500).map((entry) => row(fixed(time(entry.at)),
    (entry.transition ? `${entry.transition}: ${entry.from} to ${entry.to}` : entry.action.replaceAll("_", " "))
      + (entry.comment ? `, "${entry.comment}"` : "")
      + (entry.was == null ? "" : entry.action === "rename" ? " from " + entry.was : " from /" + entry.was),
    fileLink(entry.file_name, entry.version), fixed(entry.version ? "v" + entry.version : ""),
    `${entry.user} on ${entry.computer}`));
  return [el("h1", {}, "Changes"), el("p", { className: "quiet" }, "Newest first, up to 500."),
    table(["When", "What", "File", "Version", "Who"], rows, "Nothing has happened yet.")];
}

async function download(path, name, button) {
  button.disabled = true;
  try {
    const response = await request(path);
    // Waiting for all of it means a download that is cut short is never offered as a file.
    const url = URL.createObjectURL(await response.blob());
    el("a", { href: url, download: name }).click();
    setTimeout(() => URL.revokeObjectURL(url), 60000);
  } catch (error) {
    report(error);
  } finally {
    button.disabled = false;
  }
}

// An empty list of references must not look as if there are none.
const unread = "Added from File Explorer, so its properties and references haven't been read. "
  + "Open it in SOLIDWORKS and check it in once.";

async function showFile(name, wanted) {
  const file = await load(filePath(name));
  const number = Number(wanted) || file.latest_version;
  const version = `${filePath(name)}/versions/${number}`;
  const [card, versions, revisions, uses, usedBy, variables, exports] = await Promise.all([load(version + "/card"),
    load(filePath(name) + "/versions"), load(filePath(name) + "/revisions"), load(version + "/references"),
    load(version + "/where-used"), load("/variables"), load(filePath(name) + "/exports")]);
  const released = card.released;
  // Stored values, and those the vault works out.
  const values = { ...card.fields, ...card.worked_out };
  const cardRows = [["Part Number", card.part_number], ["Revision", released?.revision],
    ["Release Date", released && time(released.at)],
    // A retired variable still shows where it has a value.
    ...variables.filter((variable) => !variable.retired || values[variable.name] !== undefined)
      .map((variable) => [variable.name, values[variable.name] === undefined || !variable.unit
        ? values[variable.name] : values[variable.name] + " " + variable.unit])];
  const button = el("button", { type: "button" }, `Download v${number}`);
  button.onclick = () => download(version + "/content", file.name, button);
  const used = (list, empty) => table(["Name", "Version", "Quantity"],
    list.map((item) => row(fileLink(item.name, item.version), fixed("v" + item.version), fixed(String(item.quantity)))), empty);
  const replaced = ({ overwritten: before = [] }) => before.length === 0 ? "" : "(replaced "
    + (before.length === 1 ? "the one" : before.length + " others, the last") + ` from ${time(before[0].at)} by ${before[0].user})`;
  const history = versions.map((item) => {
    const release = revisions.find((revision) => revision.version === item.number);
    const line = row(fixed(link("v" + item.number, "file", file.name, item.number)),
      fixed(release ? "rev " + release.revision : ""), fixed(time(item.at)), `${item.user} on ${item.computer}`,
      fixed(size(item.size)), [item.comment, replaced(item)].filter(Boolean).join(" "));
    if (item.number === number) line.className = "current";
    return line;
  });
  const exported = exports.map((item) => {
    const get = el("button", { type: "button" }, "Download");
    get.onclick = () => download(`/exports/${item.id}/content`, item.name, get);
    return row(item.name, item.action_name, fixed("v" + item.version),
      fixed(item.revision === null ? "" : "rev " + item.revision), fixed(time(item.at)), fixed(size(item.size)), get);
  });
  return [
    breadcrumbs(file.folder),
    el("h1", {}, file.name),
    el("p", {}, file.deleted ? "Deleted" : stateText(file), file.checkout ? ", checked out by " : null,
      file.checkout ? heldBy(file) : null),
    card.unread ? el("p", {}, unread) : null,
    el("p", {}, button, number === file.latest_version ? null
      : el("span", { className: "quiet" }, `  Older version. The latest is v${file.latest_version}.`)),
    el("div", { className: "columns" },
      el("section", {}, el("h2", {}, `Data card, v${number}`), el("table", { className: "card" }, el("tbody", {},
        ...cardRows.map(([field, value]) => el("tr", {}, el("th", { scope: "row" }, field), el("td", {}, String(value ?? ""))))))),
      el("section", {}, el("h2", {}, `v${number} uses`), used(uses, card.unread ? "Not read." : "Nothing recorded."),
        el("h2", {}, `Where v${number} is used`), used(usedBy, "Nothing uses this version."))),
    el("h2", {}, "History"),
    table(["Version", "Revision", "When", "Who", "Size", "Comment"], history),
    el("h2", {}, "Exports"),
    table(["Name", "Action", "Version", "Revision", "When", "Size", ""], exported, "Nothing has been exported."),
  ];
}

function report(error) {
  if (error instanceof NeedKey) {
    if (saved.key) $("#message").textContent = "You have been signed out. Sign in again.";
    $("#message").hidden = !saved.key;
    localStorage.removeItem("pdm-key");
    main.replaceChildren();
    $("header").hidden = true;
    $("#sign-in").hidden = false;
    $("#username").focus();
    return;
  }
  $("#message").textContent = error instanceof TypeError ? "The server can't be reached." : error.message;
  $("#message").hidden = false;
}

/// Failed or overdue backups show on every page, because nobody goes looking for them.
async function showWarnings() {
  const warnings = saved.key ? await load("/warnings").catch(() => []) : [];
  $("#warnings").replaceChildren(...warnings.map((text) => el("li", {}, text)));
  $("#warnings").hidden = !warnings.length;
}

let latest = 0;
async function show() {
  const turn = ++latest;
  $("#message").hidden = true;
  showWarnings();
  if (!saved.key) return report(new NeedKey());
  $("#sign-in").hidden = true;
  $("header").hidden = false;
  const [page = "", ...rest] = location.hash.replace(/^#\/?/, "").split("/").map(decodeURIComponent);
  try {
    const content = await ({ file: () => showFile(...rest), folder: () => showFolder(rest[0]),
      search: () => showSearch(rest[0]), log: showLog, deleted: showDeleted }[page] ?? (() => showFolder("")))();
    // A slow page must not replace one that was asked for later.
    if (turn !== latest) return;
    main.replaceChildren(...content);
    document.title = main.querySelector("h1").textContent + " - PDMLite";
    if (page !== "search") $("#search").value = "";
  } catch (error) {
    if (turn !== latest) return;
    main.replaceChildren();
    report(error);
  }
}

let typing;
$("#search").addEventListener("input", (event) => {
  clearTimeout(typing);
  typing = setTimeout(() => {
    const text = event.target.value.trim();
    const target = text ? "#/search/" + encodeURIComponent(text) : "#/";
    // Typing replaces the last search, so Back leaves the search in one step.
    if (location.hash.startsWith("#/search/")) history.replaceState(null, "", target);
    else history.pushState(null, "", target);
    show();
  }, 200);
});
async function signIn() {
  const request = { username: $("#username").value, password: $("#password").value,
    computer: browserName(), read_only: true };
  const response = await fetch("/api/v1/sign-in", { method: "POST", body: JSON.stringify(request) });
  const reply = await response.json().catch(() => ({}));
  if (!response.ok) throw new Error(reply.error || "The server answered with status " + response.status);
  localStorage.setItem("pdm-key", reply.key);
  $("#password").value = "";
}

$("#sign-in").addEventListener("submit", async (event) => {
  event.preventDefault();
  const button = $("#sign-in button");
  button.disabled = true;
  $("#message").hidden = true;
  try {
    await signIn();
    show();
  } catch (error) {
    report(error);
  } finally {
    button.disabled = false;
  }
});
$("#sign-out").addEventListener("click", async () => {
  // Forgotten here whatever happens, so that nobody stays signed in by accident.
  const done = await fetch("/api/v1/sign-out", { method: "POST", headers: { Authorization: "Bearer " + saved.key } })
    .then((response) => response.ok || response.status === 401, () => false);
  localStorage.removeItem("pdm-key");
  await show();
  if (!done) {
    report(new Error(`Signed out here, but the server couldn't be told. To end the key, run: pdm key-revoke ${browserName()}`));
  }
});
window.addEventListener("hashchange", show);
show();
