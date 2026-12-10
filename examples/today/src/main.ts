import { connect } from "@stillpost/sdk";
import { mount } from "svelte";

import App from "./App.svelte";

const stillpost = await connect();
mount(App, { target: document.getElementById("app")!, props: { stillpost } });
