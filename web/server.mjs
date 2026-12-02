import http from "node:http";
import fs from "node:fs";
import fsp from "node:fs/promises";
import path from "node:path";
import os from "node:os";
import { fileURLToPath } from "node:url";

const root = path.dirname(fileURLToPath(import.meta.url));
const sdkRoot = path.resolve(root, "../packages/winc-web");
const port = Number(process.env.PORT) || 8080;
// 服务端默认可浏览根目录：可通过 WINC_ROOT 指定，默认允许当前仓库上级或用户主目录
const serverRoot = path.resolve(process.env.WINC_ROOT || os.homedir());
const defaultBrowseDir = path.resolve(process.env.WINC_WORKSPACE || path.resolve(root, ".."));

const IGNORED_DIRS = new Set([".git", "node_modules", "target", "dist", ".next", "__pycache__"]);
const MAX_FILE_BYTES = 10 * 1024 * 1024;
const MAX_TREE_FILES = 1500;

const mimeTypes = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".wasm": "application/wasm",
  ".ttf": "font/ttf",
  ".woff2": "font/woff2",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".json": "application/json; charset=utf-8",
};

const commonHeaders = {
  "Cross-Origin-Opener-Policy": "same-origin",
  "Cross-Origin-Embedder-Policy": "require-corp",
  "Cache-Control": "no-cache",
};

function sendJson(res, status, payload) {
  res.writeHead(status, {
    ...commonHeaders,
    "Content-Type": "application/json; charset=utf-8",
  });
  res.end(JSON.stringify(payload));
}

function resolveServerPath(reqPath) {
  const target = path.resolve(reqPath || defaultBrowseDir);
  if (target !== serverRoot && !target.startsWith(serverRoot + path.sep)) {
    return null;
  }
  return target;
}

function readBody(req, limit = MAX_FILE_BYTES) {
  return new Promise((resolve, reject) => {
    const chunks = [];
    let total = 0;
    req.on("data", (chunk) => {
      total += chunk.length;
      if (total > limit) {
        reject(new Error("Payload too large"));
        req.destroy();
        return;
      }
      chunks.push(chunk);
    });
    req.on("end", () => resolve(Buffer.concat(chunks)));
    req.on("error", reject);
  });
}

async function collectTree(dirPath, baseDir, outFiles, outDirs) {
  if (outFiles.length >= MAX_TREE_FILES) return;
  let entries;
  try {
    entries = await fsp.readdir(dirPath, { withFileTypes: true });
  } catch {
    return;
  }
  for (const entry of entries) {
    if (outFiles.length >= MAX_TREE_FILES) break;
    const full = path.join(dirPath, entry.name);
    const rel = path.relative(baseDir, full).split(path.sep).join("/");
    if (entry.isDirectory()) {
      if (IGNORED_DIRS.has(entry.name)) continue;
      outDirs.push(rel);
      await collectTree(full, baseDir, outFiles, outDirs);
    } else if (entry.isFile()) {
      try {
        const stat = await fsp.stat(full);
        if (stat.size <= MAX_FILE_BYTES) {
          outFiles.push({ rel, full, size: stat.size });
        }
      } catch {
        // skip unreadable
      }
    }
  }
}

async function handleApi(req, res, urlObj) {
  const pathname = urlObj.pathname;

  if (pathname === "/api/fs/list" && req.method === "GET") {
    const raw = urlObj.searchParams.get("path") || defaultBrowseDir;
    const dir = resolveServerPath(raw);
    if (!dir) {
      sendJson(res, 403, { error: `Path outside allowed root (${serverRoot})` });
      return;
    }
    try {
      const dirents = await fsp.readdir(dir, { withFileTypes: true });
      const items = dirents
        .filter((d) => !d.name.startsWith(".") || d.name === ".github" || d.name === ".winc")
        .map((d) => ({
          name: d.name,
          path: path.join(dir, d.name),
          kind: d.isDirectory() ? "dir" : "file",
        }))
        .sort((a, b) => {
          if (a.kind !== b.kind) return a.kind === "dir" ? -1 : 1;
          return a.name.localeCompare(b.name);
        });
      const parent = dir === serverRoot ? null : path.dirname(dir);
      sendJson(res, 200, {
        path: dir,
        root: serverRoot,
        parent: parent && resolveServerPath(parent) ? parent : null,
        items,
      });
    } catch (err) {
      sendJson(res, 400, { error: err.message });
    }
    return;
  }

  if (pathname === "/api/fs/tree" && req.method === "GET") {
    const raw = urlObj.searchParams.get("path") || defaultBrowseDir;
    const dir = resolveServerPath(raw);
    if (!dir) {
      sendJson(res, 403, { error: `Path outside allowed root (${serverRoot})` });
      return;
    }
    try {
      const stat = await fsp.stat(dir);
      if (!stat.isDirectory()) {
        sendJson(res, 400, { error: "Not a directory" });
        return;
      }
      const files = [];
      const dirs = [];
      await collectTree(dir, dir, files, dirs);
      const loaded = [];
      for (const f of files) {
        try {
          const buf = await fsp.readFile(f.full);
          loaded.push({ rel: f.rel, base64: buf.toString("base64") });
        } catch {
          // skip unreadable
        }
      }
      sendJson(res, 200, {
        path: dir,
        name: path.basename(dir) || "root",
        dirs,
        files: loaded,
        truncated: files.length >= MAX_TREE_FILES,
      });
    } catch (err) {
      sendJson(res, 400, { error: err.message });
    }
    return;
  }

  if (pathname === "/api/fs/file" && req.method === "GET") {
    const raw = urlObj.searchParams.get("path") || "";
    const file = resolveServerPath(raw);
    if (!file) {
      sendJson(res, 403, { error: `Path outside allowed root (${serverRoot})` });
      return;
    }
    try {
      const buf = await fsp.readFile(file);
      res.writeHead(200, {
        ...commonHeaders,
        "Content-Type": "application/octet-stream",
      });
      res.end(buf);
    } catch (err) {
      sendJson(res, 404, { error: err.message });
    }
    return;
  }

  if (pathname === "/api/fs/file" && req.method === "PUT") {
    const raw = urlObj.searchParams.get("path") || "";
    const file = resolveServerPath(raw);
    if (!file) {
      sendJson(res, 403, { error: `Path outside allowed root (${serverRoot})` });
      return;
    }
    try {
      const body = await readBody(req);
      await fsp.mkdir(path.dirname(file), { recursive: true });
      await fsp.writeFile(file, body);
      sendJson(res, 200, { ok: true, path: file, bytes: body.length });
    } catch (err) {
      sendJson(res, 500, { error: err.message });
    }
    return;
  }

  sendJson(res, 404, { error: "Unknown API endpoint" });
}

function resolveStaticFile(urlPath) {
  if (urlPath.startsWith("/@winc/web/")) {
    const rel = decodeURIComponent(urlPath.slice("/@winc/web/".length));
    const filePath = path.resolve(sdkRoot, rel);
    return filePath.startsWith(sdkRoot) ? filePath : null;
  }
  const rel = urlPath === "/" ? "index.html" : decodeURIComponent(urlPath).replace(/^\/+/, "");
  const filePath = path.resolve(root, rel);
  return filePath.startsWith(root) ? filePath : null;
}

const server = http.createServer((req, res) => {
  const urlObj = new URL(req.url || "/", `http://${req.headers.host || "localhost"}`);

  if (urlObj.pathname.startsWith("/api/fs/")) {
    handleApi(req, res, urlObj).catch((err) => {
      sendJson(res, 500, { error: err?.message || String(err) });
    });
    return;
  }

  const filePath = resolveStaticFile(urlObj.pathname);
  if (!filePath) {
    res.writeHead(403, commonHeaders);
    res.end("Forbidden");
    return;
  }

  fs.readFile(filePath, (err, data) => {
    if (err) {
      res.writeHead(404, commonHeaders);
      res.end("Not Found");
      return;
    }
    const ext = path.extname(filePath).toLowerCase();
    res.writeHead(200, {
      ...commonHeaders,
      "Content-Type": mimeTypes[ext] || "application/octet-stream",
    });
    res.end(data);
  });
});

server.listen(port, "127.0.0.1", () => {
  console.log(`Winc Web server running at http://127.0.0.1:${port}`);
  console.log(`  Server FS root: ${serverRoot}`);
  console.log(`  Default browse: ${defaultBrowseDir}`);
});
