import { createApp } from "vue";
import { createPinia } from "pinia";
import "pdfjs-dist/web/pdf_viewer.css";
import App from "./App.vue";
import { installFrontendErrorBridge } from "./lib/frontendLog";

installFrontendErrorBridge();
createApp(App).use(createPinia()).mount("#app");
