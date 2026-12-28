// The site and standalone editor share a single, origin-local recovery slot.
// Only the verified output and its report enter IndexedDB. No source buffer,
// object URL or model data is sent through a URL, a channel or localStorage.
const database = "molde.results";
const storeName = "outputs";
const slot = "last";
const mime = "model/gltf-binary";

export function outputName(file) {
  const name = file.split(/[\\/]/).pop().replace(/\.glb$/i, "")
    .replace(/[\u0000-\u001f\u007f\u202a-\u202e\u2066-\u2069]/g, "");
  return (name || "model") + "-molde.glb";
}

// Check and replace in the same transaction. An aborted write (including a
// quota error) must leave the previous result intact. A stale tab may only
// remove the specific copy the user saw.
function transaction(mode, change) {
  return new Promise((resolve, reject) => {
    const open = indexedDB.open(database, 1);
    let stopped = false;
    const timeout = setTimeout(fail, 6000);
    function fail() {
      stopped = true;
      clearTimeout(timeout);
      reject(new Error("Result storage unavailable"));
    }
    open.onblocked = open.onerror = fail;
    open.onupgradeneeded = () => open.result.createObjectStore(storeName);
    open.onsuccess = () => {
      clearTimeout(timeout);
      const db = open.result;
      if (stopped) { db.close(); return; }
      try {
        const tx = db.transaction(storeName, mode);
        const store = tx.objectStore(storeName);
        let value;
        tx.oncomplete = () => resolve(value);
        tx.onabort = fail;
        const read = store.get(slot);
        read.onsuccess = () => {
          try { value = change(read.result, store); }
          catch { tx.abort(); }
        };
      } catch { fail(); }
      finally { db.close(); }
    };
  });
}

function valid(entry) {
  const s = entry?.summary;
  return entry?.version === 1 && typeof entry.id === "string" &&
    entry.glb instanceof Blob && entry.glb.type === mime && entry.glb.size >= 20 &&
    s?.verified === true && entry.glb.size === s.bytes_out && typeof s.file === "string" &&
    Number.isSafeInteger(s.triangles_out) && Number.isSafeInteger(s.triangles_in) &&
    Array.isArray(s.clips) && s.worst && Number.isFinite(entry.created);
}

export async function saveLatest(row, example) {
  // Select fields explicitly. In particular row.local.source and the per-surface
  // trace can be far larger than the exported GLB.
  const summary = {};
  for (const key of [
    "file", "verified", "bytes_in", "bytes_out", "triangles_in", "triangles_out",
    "vertices_in", "vertices_out", "materials", "skins", "bones", "targets", "animation_channels",
    "primitives", "changed", "duration_ms", "worst", "pose_count", "protected_morph", "config",
    "pinned_vertices", "contacts_before", "contacts_after", "repaired", "shift_pct",
    "footprint_supports", "flat_normals", "levels", "pruned_accessors", "resized_images", "generated_normals"
  ]) summary[key] = row[key];
  summary.clips = row.clips.map(({name}) => ({name}));
  summary.evidence = {motion:row.evidence?.motion};
  summary.motionPasses = row.motion_checks?.length;
  const entry = {
    version:1, id:crypto.getRandomValues(new Uint32Array(4)).join("-"), created:Date.now(),
    example, summary, glb:new Blob([row.local.result], {type:mime})
  };
  if (!valid(entry)) throw new Error("Unverified result");
  return transaction("readwrite", (previous, store) => {
    if (example && valid(previous) && !previous.example) return null;
    store.put(entry, slot);
    return entry;
  });
}

// The lightweight card is usable without WebGL or the Wasm engine. A Blob
// reference lets the browser download directly from storage on a single tap.
export function mountLatest(root, {preview, onChange, onError} = {}) {
  let current, link, channel, revision = 0;
  const es = () => document.documentElement.lang === "es";
  const label = (spanish, english) => es() ? spanish : english;
  const node = (tag, cls, text) => {
    const e = document.createElement(tag);
    e.className = cls;
    e.textContent = text;
    if (tag === "button") e.type = "button";
    return e;
  };
  function render() {
    root.replaceChildren();
    root.hidden = !current;
    if (!current) return;
    const {summary:s, created} = current;
    const locale = es() ? "es-ES" : "en-US";
    const count = new Intl.NumberFormat(locale, {useGrouping:"always"});
    const bytes = s.bytes_out;
    const size = new Intl.NumberFormat(locale, {maximumFractionDigits:2}).format(bytes < 1e6 ? bytes/1e3 : bytes/1e6);
    const date = new Intl.DateTimeFormat(locale, {day:"numeric",month:"short",hour:"2-digit",minute:"2-digit"});
    const heading = node("div", "lastHeading", "");
    const title = node("strong", "lastTitle", label("Último resultado", "Last result"));
    const time = node("time", "lastTime", date.format(created));
    time.dateTime = new Date(created).toISOString();
    heading.append(title, time);
    const filename = node("bdi", "lastName", outputName(s.file));
    filename.title = filename.textContent;
    const stats = node("div", "lastStats", count.format(s.triangles_in) + " → " +
      count.format(s.triangles_out) + " tris · " + size + (bytes < 1e6 ? " kB" : " MB"));
    const actions = node("div", "lastActions", "");
    const save = node("a", "lastSave", label("Descargar GLB", "Download GLB"));
    save.href = link;
    save.download = filename.textContent;
    actions.append(save);
    if (preview) {
      const view = node("button", "lastView", label("Ver en 3D", "View in 3D"));
      view.onclick = () => preview(current);
      actions.append(view);
    }
    const remove = node("button", "lastDelete", label("Borrar", "Delete"));
    remove.onclick = async () => {
      const id = current.id;
      if (!confirm(label("¿Borrar la copia de este navegador? Tus descargas se conservarán.",
                         "Delete the copy in this browser? Your downloads will be kept."))) return;
      remove.disabled = true;
      try {
        await transaction("readwrite", (entry, store) => {
          if (entry?.id === id) store.delete(slot);
        });
        notify();
        await refresh();
      } catch {
        remove.disabled = false;
        remove.textContent = label("Reintentar borrado", "Retry delete");
      }
    };
    actions.append(remove);
    root.append(heading, filename, stats, actions);
  }
  function display(entry) {
    ++revision;
    if (current?.id === entry?.id) return;
    if (link) URL.revokeObjectURL(link);
    current = entry;
    link = current ? URL.createObjectURL(current.glb) : null;
    render();
    onChange?.(current);
  }
  // Opening the import dialog can focus its iframe during the first read.
  // All callers, including deep links to a result, await the newest read.
  let pending;
  function refresh() {
    const seq = ++revision;
    const task = transaction("readonly", row => row).then(item => {
      if (seq === revision) display(valid(item) ? item : null);
    }, () => {
      if (seq === revision) onError?.();
    }).then(() => task === pending ? current : pending);
    pending = task;
    return task;
  }
  function notify() { channel?.postMessage("refresh"); }
  try {
    channel = new BroadcastChannel(database);
    channel.onmessage = refresh;
  } catch { /* Focus and page restoration work without BroadcastChannel. */ }
  window.addEventListener("pageshow", e => { if (e.persisted) refresh(); });
  window.addEventListener("focus", refresh);
  return {refresh, render, publish(entry) { display(entry); notify(); }};
}
