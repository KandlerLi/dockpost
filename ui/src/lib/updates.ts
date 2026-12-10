const KEY = "dockpost.updates";

/** Whether Dockpost looks for a new version at start; on unless the user turned it off. */
export const updatesEnabled = (storage: Pick<Storage, "getItem">) => storage.getItem(KEY) !== "off";

export const setUpdatesEnabled = (storage: Pick<Storage, "setItem">, enabled: boolean) =>
  storage.setItem(KEY, enabled ? "on" : "off");
