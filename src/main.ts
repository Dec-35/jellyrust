import { mount } from "svelte";
import "./styles.css";
import App from "./App.svelte";
import { installErrorReporting } from "./lib/report";

installErrorReporting();

export default mount(App, { target: document.getElementById("app")! });
