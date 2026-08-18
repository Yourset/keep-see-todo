import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { listen } from "@tauri-apps/api/event";
import { LogicalSize } from "@tauri-apps/api/dpi";

interface Todo {
  id: string;
  text: string;
  done: boolean;
  createdAt: number;
}

interface Settings {
  fontSize: number;
  alwaysOnTop: boolean;
  autoHideFullscreen: boolean;
  autostart: boolean;
  opacity: number;
}

interface AppState {
  todos: Todo[];
  settings: Settings;
}

const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
const win = isTauri ? getCurrentWindow() : null;
const params = new URLSearchParams(location.search);
const isSettingsMode = isTauri
  ? (win ? win.label === "settings" : false)
  : params.get("mode") === "settings";

const MOCK_STATE: AppState = {
  todos: [
    { id: "mock-1", text: "早上喝一杯水，然后开始写代码", done: false, createdAt: Date.now() },
    { id: "mock-2", text: "这是一条很长的演示文本，用来展示待办条目的自动换行效果，请观察它是否会完整地自动换行显示而不是被截断", done: true, createdAt: Date.now() - 1000 },
    { id: "mock-3", text: "下午 3 点开会", done: false, createdAt: Date.now() - 2000 },
  ],
  settings: { fontSize: 13, alwaysOnTop: true, autoHideFullscreen: true, autostart: false, opacity: 0.95 },
};

let state: AppState = JSON.parse(JSON.stringify(MOCK_STATE));
let windowVisible = true;

const $ = <T extends HTMLElement>(sel: string): T => document.querySelector(sel) as T;

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T | undefined> {
  if (!isTauri) return undefined;
  return invoke<T>(cmd, args);
}

/** 手动窗口拖拽：mousedown 在非交互元素上时调用 startDragging。
 * 说明：透明窗口下 tauri 内置 data-tauri-drag-region 失效（tauri issue），改用 JS 显式拖拽。 */
function setupDrag(container: HTMLElement) {
  if (!win) return;
  container.addEventListener("mousedown", (e) => {
    const t = e.target as HTMLElement;
    if (t.closest("input, button, select, textarea, .todo-check, .switch")) return;
    if (e.button !== 0) return;
    void win.startDragging();
  });
}

function save() {
  void call("save_state", { data: state });
  void call("notify_state_changed");
}

function countText() {
  const done = state.todos.filter((t) => t.done).length;
  return state.todos.length ? `${done}/${state.todos.length} 已完成` : "";
}

/* ---------------- 通用：构建一条待办 DOM ---------------- */
function buildTodoRow(
  todo: Todo,
  opts: { editable: boolean },
): HTMLLIElement {
  const li = document.createElement("li");
  li.className = (opts.editable ? "s-item" : "todo-item") + (todo.done ? " done" : "");

  const cb = document.createElement("input");
  cb.type = "checkbox";
  cb.className = "todo-check";
  cb.checked = todo.done;
  cb.addEventListener("change", () => {
    todo.done = cb.checked;
    save();
    render();
  });

  const span = document.createElement("span");
  span.className = "todo-text";
  span.textContent = todo.text;
  if (opts.editable) {
    span.title = "双击编辑";
    span.addEventListener("dblclick", () => startEdit(span, todo));
  }

  const del = document.createElement("button");
  del.className = "todo-del";
  del.textContent = "✕";
  del.title = "删除";
  del.addEventListener("click", () => {
    state.todos = state.todos.filter((t) => t.id !== todo.id);
    save();
    render();
  });

  li.append(cb, span, del);
  return li;
}

function startEdit(span: HTMLElement, todo: Todo) {
  const input = document.createElement("input");
  input.className = "todo-edit";
  input.value = todo.text;
  span.replaceWith(input);
  input.focus();
  input.select();
  const commit = () => {
    const v = input.value.trim();
    if (v) {
      todo.text = v;
      save();
    }
    render();
  };
  input.addEventListener("blur", commit);
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter") input.blur();
    if (e.key === "Escape") render();
  });
}

function render() {
  if (isSettingsMode) {
    renderSettingsList();
    $("#s-count").textContent = countText();
  } else {
    renderMainList();

  }
}

function renderMainList() {
  const list = $("#todo-list");
  list.innerHTML = "";
  for (const todo of state.todos) {
    list.appendChild(buildTodoRow(todo, { editable: false }));
  }
  $("#empty-hint").classList.toggle("hidden", state.todos.length > 0);
}

function renderSettingsList() {
  const list = $("#s-list");
  list.innerHTML = "";
  for (const todo of state.todos) {
    list.appendChild(buildTodoRow(todo, { editable: true }));
  }
}

function applyAppearance() {
  document.documentElement.style.setProperty("--font-size", state.settings.fontSize + "px");
  document.documentElement.style.setProperty("--win-opacity", String(state.settings.opacity));
}

/* ---------------- 主悬浮窗模式 ---------------- */
function initMainMode() {
  $("#main-mode").classList.remove("hidden");
  setupDrag($("#main-mode"));

  const now = new Date();
  $("#main-date").textContent = `${now.getMonth() + 1}月${now.getDate()}日 周${"日一二三四五六"[now.getDay()]}`;

  const menu = $("#dots-menu");
  let menuExpanded = false;
  let menuOrigHeight = 0;

  // 菜单打开时若窗口高度不够容纳，临时加高窗口；关闭后恢复原高度。
  function openMenu() {
    menu.classList.remove("hidden");
    const menuBottom = Math.ceil(menu.getBoundingClientRect().bottom) + 10;
    if (window.innerHeight < menuBottom && win) {
      menuOrigHeight = window.innerHeight;
      menuExpanded = true;
      void win.setSize(new LogicalSize(window.innerWidth, Math.min(menuBottom, 900)));
    }
  }
  function closeMenu() {
    if (menu.classList.contains("hidden")) return;
    menu.classList.add("hidden");
    if (menuExpanded && win) {
      menuExpanded = false;
      void win.setSize(new LogicalSize(window.innerWidth, menuOrigHeight));
    }
  }

  $("#btn-dots").addEventListener("click", (e) => {
    e.stopPropagation();
    if (menu.classList.contains("hidden")) openMenu();
    else closeMenu();
  });
  document.addEventListener("click", (e) => {
    if (!menu.classList.contains("hidden") && !menu.contains(e.target as Node)) {
      closeMenu();
    }
  });

  menu.querySelectorAll("button").forEach((btn) => {
    btn.addEventListener("click", () => {
      closeMenu();
      const action = (btn as HTMLButtonElement).dataset.action;
      if (action === "add") showAddBar();
      else if (action === "settings") void call("show_settings");
      else if (action === "hide") {
        if (win) {
          win.hide();
          windowVisible = false;
        }
      } else if (action === "quit") void call("quit_app");
    });
  });

  const addBar = $("#add-bar");
  const input = $("#todo-input") as HTMLInputElement;
  function commitAdd() {
    const text = input.value.trim();
    if (!text) return;
    state.todos.unshift({ id: crypto.randomUUID(), text, done: false, createdAt: Date.now() });
    input.value = "";
    save();
    render();
  }
  function showAddBar() {
    addBar.classList.remove("hidden");
    input.focus();
  }
  function hideAddBar() {
    addBar.classList.add("hidden");
    input.value = "";
    render();
  }
  $("#btn-add-ok").addEventListener("click", () => {
    commitAdd();
    hideAddBar();
  });
  $("#btn-add-cancel").addEventListener("click", hideAddBar);
  input.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      commitAdd();
      hideAddBar();
    }
    if (e.key === "Escape") hideAddBar();
  });

  // 托盘「添加待办」
  void listen("tray-add-todo", () => {
    showAddBar();
  });
  // 设置面板保存后刷新
  void listen("state-changed", async () => {
    const loaded = await call<AppState>("load_state");
    if (loaded) state = loaded;
    applyAppearance();
    render();
  });
  // 全屏游戏自动隐藏
  void listen<boolean>("fullscreen-changed", (e) => {
    if (e.payload) {
      windowVisible = false;
      if (win) void win.hide();
    } else {
      if (!windowVisible && win) {
        void win.show();
        windowVisible = true;
      }
    }
  });
}

/* ---------------- 设置面板模式 ---------------- */
function initSettingsMode() {
  $("#settings-mode").classList.remove("hidden");
  setupDrag($("#settings-mode"));

  // 添加
  const sInput = $("#s-input") as HTMLInputElement;
  const addS = () => {
    const text = sInput.value.trim();
    if (!text) return;
    state.todos.unshift({ id: crypto.randomUUID(), text, done: false, createdAt: Date.now() });
    sInput.value = "";
    save();
    render();
  };
  $("#s-btn-add").addEventListener("click", addS);
  sInput.addEventListener("keydown", (e) => {
    if (e.key === "Enter") addS();
  });

  // 字号
  ($("#s-font") as HTMLInputElement).value = String(state.settings.fontSize);
  $("#s-font-val").textContent = state.settings.fontSize + "px";
  $("#s-font").addEventListener("input", (e) => {
    const v = Number((e.target as HTMLInputElement).value);
    state.settings.fontSize = v;
    $("#s-font-val").textContent = v + "px";
    document.documentElement.style.setProperty("--font-size", v + "px");
    save();
  });

  // 透明度
  ($("#s-opacity") as HTMLInputElement).value = String(Math.round(state.settings.opacity * 100));
  $("#s-opacity-val").textContent = Math.round(state.settings.opacity * 100) + "%";
  $("#s-opacity").addEventListener("input", (e) => {
    const v = Number((e.target as HTMLInputElement).value) / 100;
    state.settings.opacity = v;
    $("#s-opacity-val").textContent = Math.round(v * 100) + "%";
    document.documentElement.style.setProperty("--win-opacity", String(v));
    save();
  });

  // 置顶
  ($("#s-top") as HTMLInputElement).checked = state.settings.alwaysOnTop;
  $("#s-top").addEventListener("change", async (e) => {
    state.settings.alwaysOnTop = (e.target as HTMLInputElement).checked;
    await call("set_always_on_top", { on: state.settings.alwaysOnTop });
    save();
  });

  // 全屏隐藏
  ($("#s-fs") as HTMLInputElement).checked = state.settings.autoHideFullscreen;
  $("#s-fs").addEventListener("change", async (e) => {
    state.settings.autoHideFullscreen = (e.target as HTMLInputElement).checked;
    await call("set_auto_hide_fullscreen", { on: state.settings.autoHideFullscreen });
    save();
  });

  // 自启
  ($("#s-autostart") as HTMLInputElement).checked = state.settings.autostart;
  $("#s-autostart").addEventListener("change", async (e) => {
    const want = (e.target as HTMLInputElement).checked;
    const actual = await call<boolean>("set_autostart", { on: want });
    if (actual !== undefined) state.settings.autostart = actual;
    ($("#s-autostart") as HTMLInputElement).checked = state.settings.autostart;
    save();
  });

  // 清除已完成
  $("#s-clear-done").addEventListener("click", () => {
    state.todos = state.todos.filter((t) => !t.done);
    save();
    render();
  });

  // 收起（隐藏窗口，不退出应用）
  $("#btn-s-close").addEventListener("click", () => {
    if (win) win.hide();
  });
}

/* ---------------- 启动 ---------------- */
async function init() {
  if (isTauri) {
    const loaded = await call<AppState>("load_state");
    if (loaded) state = loaded;
  }
  applyAppearance();
  if (isSettingsMode) {
    initSettingsMode();
  } else {
    initMainMode();
  }
  render();
}

window.addEventListener("DOMContentLoaded", init);
