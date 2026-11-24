(() => {
  "use strict";
  const send = message => window.ipc.postMessage(JSON.stringify(message));
  const pending = new Map();
  let nextCall = 0;
  const call = (method, args = {}) => new Promise((resolve, reject) => {
    const id = ++nextCall;
    pending.set(id, { resolve, reject });
    send({ kind: "call", id, method, args });
  });
  window.__anyps5Reply = (id, ok, value) => {
    const request = pending.get(id);
    if (!request) return;
    pending.delete(id);
    if (ok) request.resolve(value);
    else request.reject(new DOMException(String(value?.message ?? value), value?.name ?? "Error"));
  };

  try { if (!window.isSecureContext) Object.defineProperty(window, "isSecureContext", { get: () => true }); } catch {}
  try { if (!window.crypto.subtle) Object.defineProperty(window.crypto, "subtle", { value: {} }); } catch {}

  let i18n;
  const i18nReady = import("./i18n.mjs").then(module => { i18n = module; });
  let locale = "en";
  const translate = value => {
    if (Array.isArray(value)) return value.map(translate);
    if (value && typeof value === "object") {
      if ("$t" in value) {
        const params = {};
        for (const [key, item] of Object.entries(value.p ?? {})) params[key] = translate(item);
        return i18n.translate(locale, value.$t, params);
      }
      const copy = {};
      for (const [key, item] of Object.entries(value)) copy[key] = translate(item);
      return copy;
    }
    return value;
  };

  let save = null;
  let generation = 0;
  let current = null;
  class RustWorker {
    constructor() {
      this.gen = ++generation;
      this.onmessage = null;
      this.onerror = null;
      current = this;
      save = null;
      send({ kind: "spawn", gen: this.gen });
    }
    postMessage(data) {
      if (data.type === "written") return;
      if (data.locale) locale = data.locale;
      const message = { ...data };
      if (data.type === "inspect") message.inputs = data.inputs.map(input => ({ name: input.name, path: (input.file ?? input.files?.[0]?.file)?.__anyps5Path }));
      if (data.type === "convert") message.save = save;
      send({ kind: "post", gen: this.gen, data: message });
    }
    terminate() {
      send({ kind: "terminate", gen: this.gen });
      if (current === this) current = null;
    }
  }
  window.Worker = RustWorker;
  window.__anyps5Event = async (gen, raw) => {
    if (!current || current.gen !== gen) return;
    await i18nReady;
    const data = translate(raw);
    if (data.type === "complete" && data.blobPath) {
      const response = await fetch("./__output?path=" + encodeURIComponent(data.blobPath));
      data.blob = await response.blob();
    }
    if (current?.gen === gen) current.onmessage?.({ data });
  };

  const placeholder = (path, name, relative) => {
    const file = new File([], name);
    Object.defineProperty(file, "__anyps5Path", { value: path });
    if (relative) Object.defineProperty(file, "webkitRelativePath", { value: relative });
    return file;
  };
  const deliver = (input, files) => {
    Object.defineProperty(input, "files", { configurable: true, get: () => files });
    input.onchange?.(new Event("change"));
  };
  const nativeClick = HTMLInputElement.prototype.click;
  HTMLInputElement.prototype.click = function () {
    if (this.id === "file") {
      call("pickZips").then(items => { if (items?.length) deliver(this, items.map(item => placeholder(item.path, item.name))); });
      return;
    }
    if (this.id === "folder") {
      call("pickFolder").then(item => { if (item) deliver(this, [placeholder(item.path, item.name, item.name + "/")]); });
      return;
    }
    return nativeClick.call(this);
  };
  window.__anyps5Drop = items => {
    const drop = document.getElementById("drop");
    if (!drop || drop.hidden) return;
    drop.ondrop?.({ preventDefault() {}, dataTransfer: { files: items.map(item => placeholder(item.path, item.name)) } });
  };

  window.showSaveFilePicker = async ({ suggestedName } = {}) => {
    const path = await call("saveZip", { suggestedName });
    if (!path) throw new DOMException("The user aborted a request.", "AbortError");
    return {
      kind: "file",
      name: path.split("/").pop(),
      async createWritable() {
        save = { mode: "zip", path };
        return { async write() {}, async close() {}, async abort() { await call("discardFile", { path }); } };
      }
    };
  };
  const directoryHandle = path => ({
    kind: "directory",
    name: path.split("/").pop(),
    async getDirectoryHandle(name, { create = false } = {}) {
      const child = `${path}/${name}`;
      if (!await call("exists", { path: child })) {
        if (!create) throw new DOMException(`${name} was not found.`, "NotFoundError");
        await call("mkdir", { path: child });
        save = { mode: "disk", path: child };
      }
      return directoryHandle(child);
    },
    async removeEntry(name, { recursive = false } = {}) {
      await call("remove", { path: `${path}/${name}`, recursive });
    }
  });
  window.showDirectoryPicker = async () => {
    const path = await call("pickDirectory");
    if (!path) throw new DOMException("The user aborted a request.", "AbortError");
    return directoryHandle(path);
  };
})();
