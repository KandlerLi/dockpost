import { connect } from "@stillpost/sdk";
import { mount } from "svelte";

import App from "./App.svelte";
import "./base.css";
import { lang } from "./i18n.svelte";

const target = document.getElementById("app");
if (!target) throw new Error("missing #app element");
const stillpost = await connect();
lang.current = stillpost.language;
stillpost.on("language", ({ language }) => (lang.current = language));
mount(App, { target, props: { stillpost } });
