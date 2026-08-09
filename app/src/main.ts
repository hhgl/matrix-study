import { createApp } from "vue";
import { createPinia } from "pinia";
import App from "./App.vue";
import { installFrontendErrorBridge } from "./lib/frontendLog";

installFrontendErrorBridge();
createApp(App).use(createPinia()).mount("#app");
