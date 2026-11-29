import { mount } from "svelte";
import "@fontsource/oxanium/500.css";
import "@fontsource/oxanium/600.css";
import "@fontsource/oxanium/700.css";
import App from "./App.svelte";
import "./app.css";

mount(App, { target: document.getElementById("app")! });
