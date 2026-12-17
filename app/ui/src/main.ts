import { mount } from "svelte";
import "./app.css";
import App from "./App.svelte";
import Flyout from "./Flyout.svelte";
import Overlay from "./Overlay.svelte";

// The same front end draws all three windows: the main window, the tray flyout (?view=flyout)
// and the volume overlay (?view=overlay).
const view = new URLSearchParams(window.location.search).get("view");
if (view === "flyout" || view === "overlay") document.documentElement.classList.add(`${view}-view`);
const page = view === "flyout" ? Flyout : view === "overlay" ? Overlay : App;
const app = mount(page, { target: document.getElementById("app")! });

export default app;
