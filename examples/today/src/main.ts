import { connect } from "@dockpost/sdk";
import { mount } from "svelte";

import App from "./App.svelte";

const dockpost = await connect();
mount(App, { target: document.getElementById("app")!, props: { dockpost } });
