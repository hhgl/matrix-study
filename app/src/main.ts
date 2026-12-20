import { createApp } from "vue";
import { createPinia } from "pinia";
import "pdfjs-dist/web/pdf_viewer.css";
// KaTeX ships its fonts/metrics as CSS; without it every formula is laid out
// as plain inline text (the MathML annotation shows through as literal $i$).
import "katex/dist/katex.min.css";
import App from "./App.vue";
import { installFrontendErrorBridge } from "./lib/frontendLog";
import { restoreWindowBounds, trackWindowBounds } from "./lib/windowBounds";

installFrontendErrorBridge();
// Re-apply the remembered window frame before any content lays out, so the
// first paint is already at the final size (no late reflow stutter).
void restoreWindowBounds();
trackWindowBounds();
createApp(App).use(createPinia()).mount("#app");
