import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import { createReadStream, readdirSync } from "node:fs";
import { readFile, stat } from "node:fs/promises";
import { join, resolve } from "node:path";
import type { Plugin } from "vite";

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;

const PDFJS_DIST = resolve(__dirname, "node_modules/pdfjs-dist");

/**
 * pdf.js fetches its codec WASM binaries (jbig2.wasm, openjpeg.wasm, qcms_bg.wasm)
 * from a directory given as the `wasmUrl` getDocument() option, using their
 * literal filenames. The scanned body pages of this textbook carry a JBIG2
 * layer; without these files the worker fails with "Jbig2 failed to initialize"
 * and silently skips the page image, producing blank pages (the non-scanned
 * cover has no JBIG2 and renders fine).
 *
 * This plugin serves <WASM_URL_PREFIX><file> from pdfjs-dist/wasm in dev and
 * copies each wasm binary into the build output under the same prefix, keeping
 * the literal filenames pdf.js expects.
 */
const WASM_URL_PREFIX = "/pdfjs-wasm/";
function pdfjsWasmPlugin(): Plugin {
  return {
    name: "pdfjs-wasm",
    configureServer(server) {
      server.middlewares.use(async (req, res, next) => {
        if (!req.url || !req.url.startsWith(WASM_URL_PREFIX)) return next();
        const name = decodeURIComponent(
          req.url.slice(WASM_URL_PREFIX.length).split("?")[0],
        );
        // Guard against path traversal.
        if (name.includes("/") || name.includes("\\")) return next();
        const file = join(PDFJS_DIST, "wasm", name);
        try {
          const s = await stat(file);
          if (!s.isFile()) return next();
          res.setHeader("Content-Length", s.size);
          if (name.endsWith(".wasm"))
            res.setHeader("Content-Type", "application/wasm");
          createReadStream(file).pipe(res);
        } catch {
          next();
        }
      });
    },
    async generateBundle() {
      const dir = join(PDFJS_DIST, "wasm");
      for (const name of readdirSync(dir)) {
        if (!name.endsWith(".wasm")) continue;
        const source = await readFile(join(dir, name));
        this.emitFile({
          type: "asset",
          fileName: `pdfjs-wasm/${name}`,
          source,
        });
      }
    },
  };
}

// https://vite.dev/config/
export default defineConfig(async () => ({
  plugins: [vue(), pdfjsWasmPlugin()],

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
