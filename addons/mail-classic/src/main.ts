import { connect } from "@stillpost/sdk";
import { mount } from "svelte";

import App from "./App.svelte";
import "./base.css";

const target = document.getElementById("app");
if (!target) throw new Error("missing #app element");
mount(App, { target, props: { stillpost: await connect() } });
