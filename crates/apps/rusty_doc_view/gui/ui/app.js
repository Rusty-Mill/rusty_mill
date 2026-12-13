const { invoke } = window.__TAURI__.core;
const list = document.getElementById("docs");
const errorLine = document.getElementById("error");

async function call(cmd, args) {
  errorLine.textContent = "";
  try {
    await invoke(cmd, args);
  } catch (e) {
    errorLine.textContent = String(e);
  }
  await refresh();
}

function row(doc) {
  const li = document.createElement("li");
  const title = document.createElement("span");
  title.className = "title";
  title.textContent = doc.title;
  title.onclick = () => call("open_doc", { id: doc.id });
  const pin = document.createElement("button");
  pin.textContent = doc.pinned ? "★" : "☆";
  pin.title = doc.pinned ? "Unpin" : "Pin";
  pin.onclick = () => call("pin", { id: doc.id, pinned: !doc.pinned });
  const del = document.createElement("button");
  del.textContent = "✕";
  del.title = "Remove from list";
  del.onclick = () => call("remove", { id: doc.id });
  li.append(title, pin, del);
  return li;
}

async function refresh() {
  const docs = await invoke("library_list");
  list.replaceChildren(...docs.map(row));
}

document.getElementById("open").onsubmit = async (ev) => {
  ev.preventDefault();
  const input = document.getElementById("link");
  await call("open_link", { input: input.value });
  if (!errorLine.textContent) input.value = "";
};

// Doc windows report their titles in the background; pick them up on return.
window.addEventListener("focus", refresh);
refresh();
