// SPDX-FileCopyrightText: 2026 Tod Kurt / todbot for ThingM Corporation
// SPDX-License-Identifier: GPL-3.0-or-later

import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

type Target = "AllAudio" | { MacBundle: { bundle_id: string } } | { WinExe: { exe_name: string } };

interface Settings {
  enabled: boolean;
  target: Target;
  target_name: string;
  threshold_db: number;
  min_on_ms: number;
  hold_ms: number;
  pattern: "strobe" | "pulse" | "solid";
  color: string;
  flash_count: number;
  max_flash_secs: number;
  launch_at_login: boolean;
}

interface Status {
  level_db: number;
  peak_db: number;
  state: "idle" | "arming" | "sounding" | "holding";
  flashing: boolean;
  capturing: boolean;
  waiting_for_target: boolean;
  error: string | null;
  enabled: boolean;
  devices: number;
  maybe_no_permission: boolean;
  per_app_supported: boolean;
  blink1control_running: boolean;
}

interface TargetInfo {
  target: Target;
  display_name: string;
  is_playing: boolean;
}

// Meter scale. Same as the threshold slider's min / max, and as
// THRESHOLD_RANGE in commands.rs.
const DB_MIN = -70;
const DB_MAX = -10;
const TARGETS_REFRESH_MS = 2000;
const LATEST_RELEASE_URL = "https://api.github.com/repos/todbot/blink1-soundflash/releases/latest";
const UPDATE_CHECK_MS = 24 * 60 * 60 * 1000;
const IS_MAC = navigator.userAgent.includes("Mac");

function el<T extends HTMLElement>(id: string): T {
  const e = document.getElementById(id);
  if (!e) throw new Error(`missing #${id}`);
  return e as T;
}

const ui = {
  enabled: el<HTMLInputElement>("enabled"),
  pin: el<HTMLInputElement>("pin"),
  state: el<HTMLElement>("state"),
  warnings: el<HTMLUListElement>("warnings"),
  targets: el<HTMLElement>("targets"),
  choose: el<HTMLButtonElement>("choose"),
  level: el<HTMLElement>("level"),
  peak: el<HTMLElement>("peak"),
  threshold: el<HTMLInputElement>("threshold"),
  levelDb: el<HTMLOutputElement>("level-db"),
  thresholdDb: el<HTMLOutputElement>("threshold-db"),
  pattern: el<HTMLSelectElement>("pattern"),
  color: el<HTMLInputElement>("color"),
  count: el<HTMLSelectElement>("count"),
  countHint: el<HTMLElement>("count-hint"),
  test: el<HTMLButtonElement>("test"),
  devices: el<HTMLElement>("devices"),
  login: el<HTMLInputElement>("login"),
  quit: el<HTMLButtonElement>("quit"),
  versionText: el<HTMLElement>("version-text"),
  download: el<HTMLButtonElement>("download"),
};

let settings: Settings;
let running: TargetInfo[] = [];
let actionError: string | null = null;
let lastWarnings = "";
let lastTargets = "";

const targetKey = (t: Target) => JSON.stringify(t);

function targetName(): string {
  if (settings.target === "AllAudio") return "all system audio";
  const info = running.find((r) => targetKey(r.target) === targetKey(settings.target));
  return info?.display_name || settings.target_name || "the app";
}

function percent(db: number): number {
  return (100 * (Math.min(DB_MAX, Math.max(DB_MIN, db)) - DB_MIN)) / (DB_MAX - DB_MIN);
}

async function save(change: Partial<Settings>) {
  settings = { ...settings, ...change };
  renderSettings();
  try {
    await invoke("set_settings", { settings });
    actionError = null;
  } catch (e) {
    actionError = String(e);
  }
}

function renderSettings() {
  ui.enabled.checked = settings.enabled;
  ui.threshold.value = String(settings.threshold_db);
  ui.thresholdDb.value = String(Math.round(settings.threshold_db));
  ui.pattern.value = settings.pattern;
  ui.color.value = settings.color.toLowerCase();
  // solid has no separate flashes to count
  ui.count.disabled = settings.pattern === "solid";
  ui.count.value = String(settings.flash_count);
  ui.countHint.textContent =
    settings.pattern === "solid"
      ? "Solid stays lit until the sound stops."
      : settings.flash_count === 0
        ? ""
        : "A short sound gives this many flashes. A long one keeps flashing until it stops.";
  ui.login.checked = settings.launch_at_login;
  renderTargets();
}

function renderTargets() {
  const options: TargetInfo[] = [
    { target: "AllAudio", display_name: "All system audio", is_playing: false },
    ...running,
  ];
  const selected = targetKey(settings.target);
  if (!options.some((o) => targetKey(o.target) === selected)) {
    options.splice(1, 0, {
      target: settings.target,
      display_name: `${targetName()} (not running)`,
      is_playing: false,
    });
  }

  // skip the rebuild when nothing changed, so focus and scroll survive
  const snapshot = JSON.stringify([options, selected]);
  if (snapshot === lastTargets) return;
  lastTargets = snapshot;

  ui.targets.replaceChildren(
    ...options.map((o) => {
      const label = document.createElement("label");
      const radio = document.createElement("input");
      radio.type = "radio";
      radio.name = "target";
      radio.checked = targetKey(o.target) === selected;
      radio.addEventListener("change", () => {
        const name = o.target === "AllAudio" ? "" : o.display_name;
        void save({ target: o.target, target_name: name });
      });
      label.append(radio, o.display_name);
      if (o.is_playing) {
        const playing = document.createElement("span");
        playing.className = "playing";
        playing.textContent = "playing";
        label.append(playing);
      }
      return label;
    }),
  );
}

function renderStatus(st: Status) {
  ui.level.style.width = `${percent(st.level_db)}%`;
  ui.peak.style.left = `${percent(st.peak_db)}%`;
  ui.peak.hidden = st.peak_db <= DB_MIN;
  ui.levelDb.value = st.level_db <= -100 ? "–" : String(Math.round(st.level_db));

  let text: string;
  if (!st.enabled) text = "Off";
  else if (st.flashing) text = "SOUND DETECTED";
  else if (st.error) text = "Can't listen";
  else if (st.waiting_for_target) text = `Waiting for ${targetName()} to play sound`;
  else if (st.capturing) text = `Listening to ${targetName()}`;
  else text = "Starting…";
  if (ui.state.textContent !== text) ui.state.textContent = text;
  ui.state.classList.toggle("sound", st.enabled && st.flashing);

  const devices =
    st.devices === 0
      ? "No blink(1) found. Plug one in."
      : st.devices === 1
        ? "1 blink(1) connected"
        : `${st.devices} blink(1)s connected`;
  if (ui.devices.textContent !== devices) ui.devices.textContent = devices;
  ui.devices.classList.toggle("missing", st.devices === 0);

  renderWarnings(st);
}

function renderWarnings(st: Status) {
  const warnings: { text: string; permission?: boolean }[] = [];
  const howToAllow =
    'In Privacy Settings, under "System Audio Recording Only", turn on blink1-soundflash. Then quit and reopen it.';
  if (st.enabled && st.error && IS_MAC) {
    warnings.push({
      text: `Can't listen to sound: ${st.error}. blink1-soundflash may need permission to record system audio. ${howToAllow}`,
      permission: true,
    });
  } else if (st.enabled && st.error) {
    warnings.push({ text: `Can't listen to sound: ${st.error}.` });
  } else if (st.enabled && st.maybe_no_permission) {
    warnings.push({
      text: `Sound is playing, but blink1-soundflash can't hear it. It probably needs permission to record system audio. ${howToAllow}`,
      permission: true,
    });
  }
  if (!st.per_app_supported) {
    warnings.push({
      text: "Listening to one app needs Windows 11. On this PC, use All system audio.",
    });
  }
  ui.choose.hidden = !st.per_app_supported;
  if (st.blink1control_running) {
    warnings.push({
      text: "Blink1Control2 is also running. Both apps set the blink(1) color, so flashes may look wrong. Quit Blink1Control2 while you use this app.",
    });
  }
  if (actionError) warnings.push({ text: actionError });

  const snapshot = JSON.stringify(warnings);
  if (snapshot === lastWarnings) return;
  lastWarnings = snapshot;

  ui.warnings.replaceChildren(
    ...warnings.map((w) => {
      const li = document.createElement("li");
      li.textContent = w.text;
      if (w.permission) {
        const button = document.createElement("button");
        button.type = "button";
        button.textContent = "Open Privacy Settings";
        button.addEventListener("click", () => void invoke("open_permission_settings"));
        li.append(document.createElement("br"), button);
      }
      return li;
    }),
  );
}

async function refreshTargets() {
  if (document.hidden) return;
  try {
    running = await invoke<TargetInfo[]>("list_targets");
    renderTargets();
  } catch (e) {
    actionError = String(e);
  }
}

function isNewer(latest: string, current: string): boolean {
  const parts = (v: string) => v.replace(/^v/, "").split(".").map((n) => parseInt(n, 10) || 0);
  const [a, b] = [parts(latest), parts(current)];
  for (let i = 0; i < 3; i++) {
    if ((a[i] ?? 0) !== (b[i] ?? 0)) return (a[i] ?? 0) > (b[i] ?? 0);
  }
  return false;
}

// Offline or rate limited: say nothing, the next check may work.
async function checkForUpdate(current: string) {
  try {
    const res = await fetch(LATEST_RELEASE_URL);
    if (!res.ok) return;
    const latest = String((await res.json()).tag_name ?? "").replace(/^v/, "");
    if (!isNewer(latest, current)) return;
    ui.versionText.textContent = `Version ${latest} is available`;
    ui.versionText.classList.add("update");
    ui.download.hidden = false;
  } catch {
    return;
  }
}

async function init() {
  settings = await invoke<Settings>("get_settings");
  renderSettings();
  renderStatus(await invoke<Status>("get_status"));
  await refreshTargets();

  await listen<Status>("status", (e) => renderStatus(e.payload));
  await listen<Settings>("settings", (e) => {
    // the tray menu can change settings too
    settings = { ...e.payload, launch_at_login: settings.launch_at_login };
    renderSettings();
  });
  setInterval(() => void refreshTargets(), TARGETS_REFRESH_MS);
  document.addEventListener("visibilitychange", () => void refreshTargets());
  window.addEventListener("focus", () => void refreshTargets());

  ui.enabled.addEventListener("change", () => void save({ enabled: ui.enabled.checked }));
  ui.pin.addEventListener("change", () => void invoke("set_pinned", { pinned: ui.pin.checked }));
  ui.threshold.addEventListener("input", () => {
    void save({ threshold_db: Number(ui.threshold.value) });
  });
  ui.pattern.addEventListener("change", () => {
    void save({ pattern: ui.pattern.value as Settings["pattern"] });
  });
  ui.color.addEventListener("change", () => void save({ color: ui.color.value }));
  ui.count.addEventListener("change", () => void save({ flash_count: Number(ui.count.value) }));
  ui.login.addEventListener("change", () => void save({ launch_at_login: ui.login.checked }));
  ui.test.addEventListener("click", () => void invoke("test_flash"));
  ui.quit.addEventListener("click", () => void invoke("quit"));
  ui.download.addEventListener("click", () => void invoke("open_download_page"));
  ui.choose.addEventListener("click", async () => {
    try {
      const chosen = await invoke<TargetInfo | null>("choose_app");
      if (chosen) await save({ target: chosen.target, target_name: chosen.display_name });
    } catch (e) {
      actionError = String(e);
    }
  });

  const version = await getVersion();
  ui.versionText.textContent = `Version ${version}`;
  void checkForUpdate(version);
  setInterval(() => void checkForUpdate(version), UPDATE_CHECK_MS);
}

void init();
