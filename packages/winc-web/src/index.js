import init, {
  start_winc,
  set_fs_callbacks,
  memfs_reset_root,
  memfs_mkdir,
  memfs_put_file,
  complete_pick,
} from "../pkg/winc_web.js";

async function fetchBytes(url) {
  const res = await fetch(url);
  if (!res.ok) {
    throw new Error(`Failed to fetch ${url}: ${res.status} ${res.statusText}`);
  }
  return new Uint8Array(await res.arrayBuffer());
}

function base64ToBytes(b64) {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) {
    out[i] = bin.charCodeAt(i);
  }
  return out;
}

/**
 * Lightweight modal dialog for browsing and selecting a folder/file on the server.
 */
function openServerPickerDialog(apiBase, mode, initialPath) {
  return new Promise((resolve) => {
    const overlay = document.createElement("div");
    overlay.style.cssText =
      "position:fixed;inset:0;z-index:9999;background:rgba(0,0,0,0.45);display:flex;align-items:center;justify-content:center;font-family:system-ui,-apple-system,sans-serif;";

    const dialog = document.createElement("div");
    dialog.style.cssText =
      "width:min(560px,92vw);max-height:78vh;background:#ffffff;color:#18181b;border-radius:12px;box-shadow:0 20px 50px rgba(0,0,0,0.28);display:flex;flex-direction:column;overflow:hidden;";

    const header = document.createElement("div");
    header.style.cssText =
      "padding:14px 16px;border-bottom:1px solid #e4e4e7;display:flex;align-items:center;justify-content:space-between;gap:8px;";
    const title = document.createElement("div");
    title.style.cssText = "font-weight:600;font-size:14px;";
    title.textContent =
      mode === "folder"
        ? "Open Server Folder"
        : mode === "save"
          ? "Save File on Server"
          : "Open Server File";
    const closeBtn = document.createElement("button");
    closeBtn.textContent = "×";
    closeBtn.style.cssText =
      "border:none;background:transparent;font-size:18px;cursor:pointer;color:#71717a;padding:0 4px;";
    header.append(title, closeBtn);

    const pathBar = document.createElement("div");
    pathBar.style.cssText =
      "padding:8px 16px;background:#f4f4f5;border-bottom:1px solid #e4e4e7;font-size:12px;font-family:monospace;color:#3f3f46;word-break:break-all;";

    const list = document.createElement("div");
    list.style.cssText = "flex:1;overflow-y:auto;padding:6px 8px;min-height:240px;";

    const footer = document.createElement("div");
    footer.style.cssText =
      "padding:10px 16px;border-top:1px solid #e4e4e7;display:flex;align-items:center;justify-content:flex-end;gap:8px;";

    const nameInput = document.createElement("input");
    nameInput.type = "text";
    nameInput.placeholder = "filename.txt";
    nameInput.style.cssText =
      "flex:1;padding:6px 10px;border:1px solid #d4d4d8;border-radius:6px;font-size:13px;display:none;";

    const cancelBtn = document.createElement("button");
    cancelBtn.textContent = "Cancel";
    cancelBtn.style.cssText =
      "padding:6px 12px;border:1px solid #d4d4d8;background:#fff;border-radius:6px;cursor:pointer;font-size:13px;";

    const confirmBtn = document.createElement("button");
    confirmBtn.textContent =
      mode === "folder" ? "Open Folder" : mode === "save" ? "Save Here" : "Open File";
    confirmBtn.style.cssText =
      "padding:6px 14px;border:none;background:#2563eb;color:#fff;border-radius:6px;cursor:pointer;font-size:13px;font-weight:500;";

    if (mode === "save") {
      nameInput.style.display = "block";
      footer.append(nameInput);
    }
    footer.append(cancelBtn, confirmBtn);
    dialog.append(header, pathBar, list, footer);
    overlay.append(dialog);
    document.body.appendChild(overlay);

    let currentDir = initialPath || "";
    let selectedFile = null;

    const cleanup = (result) => {
      window.removeEventListener("keydown", onKey);
      overlay.remove();
      const canvas = document.getElementById("winc-canvas");
      if (canvas) canvas.focus();
      resolve(result);
    };

    const onKey = (e) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        cleanup(null);
      }
    };
    window.addEventListener("keydown", onKey, true);
    closeBtn.onclick = () => cleanup(null);
    cancelBtn.onclick = () => cleanup(null);
    overlay.onclick = (e) => {
      if (e.target === overlay) cleanup(null);
    };

    confirmBtn.onclick = () => {
      if (mode === "folder") {
        cleanup(currentDir || null);
      } else if (mode === "save") {
        const name = nameInput.value.trim();
        if (!name || !currentDir) return;
        cleanup(`${currentDir.replace(/\/+$/, "")}/${name}`);
      } else if (selectedFile) {
        cleanup(selectedFile);
      }
    };

    async function loadDir(targetPath) {
      list.innerHTML = '<div style="padding:16px;color:#71717a;font-size:13px;">Loading…</div>';
      selectedFile = null;
      const qs = targetPath ? `?path=${encodeURIComponent(targetPath)}` : "";
      try {
        const res = await fetch(`${apiBase}/list${qs}`);
        const data = await res.json();
        if (!res.ok) throw new Error(data.error || res.statusText);
        currentDir = data.path;
        pathBar.textContent = currentDir;
        list.innerHTML = "";

        if (data.parent) {
          const up = document.createElement("div");
          up.textContent = "📁 ..";
          up.style.cssText =
            "padding:7px 10px;border-radius:6px;cursor:pointer;font-size:13px;color:#3f3f46;";
          up.onmouseenter = () => (up.style.background = "#f4f4f5");
          up.onmouseleave = () => (up.style.background = "transparent");
          up.onclick = () => loadDir(data.parent);
          list.appendChild(up);
        }

        for (const item of data.items) {
          if (mode === "folder" && item.kind !== "dir") continue;
          const row = document.createElement("div");
          row.textContent = `${item.kind === "dir" ? "📁" : "📄"} ${item.name}`;
          row.style.cssText =
            "padding:7px 10px;border-radius:6px;cursor:pointer;font-size:13px;display:flex;align-items:center;";
          row.onmouseenter = () => {
            if (selectedFile !== item.path) row.style.background = "#f4f4f5";
          };
          row.onmouseleave = () => {
            if (selectedFile !== item.path) row.style.background = "transparent";
          };
          row.onclick = () => {
            if (item.kind === "dir") {
              loadDir(item.path);
            } else if (mode === "file") {
              selectedFile = item.path;
              for (const child of list.children) child.style.background = "transparent";
              row.style.background = "#dbeafe";
            } else if (mode === "save") {
              nameInput.value = item.name;
            }
          };
          row.ondblclick = () => {
            if (item.kind === "file" && mode === "file") {
              cleanup(item.path);
            }
          };
          list.appendChild(row);
        }
      } catch (err) {
        list.innerHTML = `<div style="padding:16px;color:#dc2626;font-size:13px;">Failed to list directory: ${err.message}</div>`;
      }
    }

    loadDir(initialPath);
  });
}

function createServerFsBridge(apiBase) {
  let lastDir = "";

  async function mountServerFolder(serverDir) {
    const res = await fetch(`${apiBase}/tree?path=${encodeURIComponent(serverDir)}`);
    const data = await res.json();
    if (!res.ok) {
      throw new Error(data.error || res.statusText);
    }
    const root = data.path;
    memfs_reset_root(root);
    for (const rel of data.dirs) {
      memfs_mkdir(`${root}/${rel}`);
    }
    for (const file of data.files) {
      memfs_put_file(`${root}/${file.rel}`, base64ToBytes(file.base64));
    }
    lastDir = root;
    return root;
  }

  async function mountServerFile(serverFile) {
    const res = await fetch(`${apiBase}/file?path=${encodeURIComponent(serverFile)}`);
    if (!res.ok) {
      throw new Error(`Failed to read ${serverFile}: ${res.statusText}`);
    }
    const buf = new Uint8Array(await res.arrayBuffer());
    memfs_put_file(serverFile, buf);
    const slash = serverFile.lastIndexOf("/");
    if (slash > 0) lastDir = serverFile.slice(0, slash);
    return serverFile;
  }

  async function onPick(id, mode) {
    try {
      const picked = await openServerPickerDialog(apiBase, mode, lastDir);
      if (!picked) {
        complete_pick(id, undefined);
        return;
      }
      if (mode === "folder") {
        const root = await mountServerFolder(picked);
        complete_pick(id, root);
      } else if (mode === "file") {
        const filePath = await mountServerFile(picked);
        complete_pick(id, filePath);
      } else if (mode === "save") {
        complete_pick(id, picked);
      } else {
        complete_pick(id, undefined);
      }
    } catch (err) {
      console.error("Server FS pick failed:", err);
      complete_pick(id, undefined);
    }
  }

  async function onSave(filePath, bytes) {
    try {
      const res = await fetch(`${apiBase}/file?path=${encodeURIComponent(filePath)}`, {
        method: "PUT",
        headers: { "Content-Type": "application/octet-stream" },
        body: bytes,
      });
      if (!res.ok) {
        console.error("Server FS save failed:", filePath, res.statusText);
      }
    } catch (err) {
      console.error("Server FS save error:", filePath, err);
    }
  }

  return { onPick, onSave, mountServerFolder };
}

/**
 * Initialize and mount Winc WebAssembly editor onto `<canvas id="winc-canvas">`.
 *
 * @param {object} options
 * @param {{ ui: string | Uint8Array, mono: string | Uint8Array }} options.fonts
 * @param {string} [options.apiBase="/api/fs"]
 * @param {string} [options.folder] Server folder path to open on launch (defaults to URL `?folder=` or server default workspace).
 * @param {string | URL} [options.wasmUrl]
 */
export async function mountWinc(options) {
  const apiBase = options.apiBase || "/api/fs";
  const uiPromise =
    options.fonts.ui instanceof Uint8Array
      ? Promise.resolve(options.fonts.ui)
      : fetchBytes(options.fonts.ui);
  const monoPromise =
    options.fonts.mono instanceof Uint8Array
      ? Promise.resolve(options.fonts.mono)
      : fetchBytes(options.fonts.mono);
  const cjkPromise = !options.fonts.cjk
    ? Promise.resolve(undefined)
    : options.fonts.cjk instanceof Uint8Array
      ? Promise.resolve(options.fonts.cjk)
      : fetchBytes(options.fonts.cjk);

  const [, uiFont, monoFont, cjkFont] = await Promise.all([
    options.wasmUrl ? init(options.wasmUrl) : init(),
    uiPromise,
    monoPromise,
    cjkPromise,
  ]);

  const { onPick, onSave, mountServerFolder } = createServerFsBridge(apiBase);
  set_fs_callbacks(onPick, onSave);

  const queryFolder = new URLSearchParams(window.location.search).get("folder");
  const targetFolder = options.folder ?? queryFolder ?? "";
  let openedRoot;
  try {
    openedRoot = await mountServerFolder(targetFolder);
  } catch (err) {
    console.warn("Failed to open default server folder:", targetFolder, err);
  }

  start_winc(uiFont, monoFont, cjkFont, openedRoot);
}
