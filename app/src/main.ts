import { createApp } from "vue";
import { createPinia } from "pinia";
import "pdfjs-dist/web/pdf_viewer.css";
// KaTeX ships its fonts/metrics as CSS; without it every formula is laid out
// as plain inline text (the MathML annotation shows through as literal $i$).
import "katex/dist/katex.min.css";
import App from "./App.vue";
import { installFrontendErrorBridge } from "./lib/frontendLog";

installFrontendErrorBridge();
createApp(App).use(createPinia()).mount("#app");
