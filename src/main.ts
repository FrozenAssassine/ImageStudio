import { mount } from "svelte";
import "./app.css";
import App from "./App.svelte";

// disable the browser context menu except in text fields
window.addEventListener("contextmenu", (e) => {
  const t = e.target as HTMLElement;
  if (!(t instanceof HTMLInputElement || t instanceof HTMLTextAreaElement)) e.preventDefault();
});

const app = mount(App, { target: document.getElementById("app")! });

export default app;
