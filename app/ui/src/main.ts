import { mount } from "svelte";
import "./app.css";
import App from "./App.svelte";
import Flyout from "./Flyout.svelte";

// The same front end draws both windows: the main window, and the tray flyout (?view=flyout).
const flyout = new URLSearchParams(window.location.search).get("view") === "flyout";
if (flyout) document.documentElement.classList.add("flyout-view");
const app = mount(flyout ? Flyout : App, { target: document.getElementById("app")! });

export default app;
