import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { startEngineStore, startLocalEngineStore } from "./engineStore";
import {
  applyDemoCommand,
  buildDemoActivity,
  buildDemoSnapshot,
  parseDemoHold,
} from "./demoEngine";
import { startActivityFeed, startLocalActivityFeed } from "../utils/activityFeed";
import { createAppApi, type InvokeFn, type ListenFn } from "./appApi";

const invokeFn: InvokeFn = (command, args) => invoke(command, args);
const listenFn: ListenFn = (event, handler) => listen(event, (e) => handler(e.payload));

/** Tells Rust the UI is on the page, so it shows the window (hidden until then). */
export function reportUiReady(): void {
  void invoke("app_ui_ready");
}

export function installAppApi(): void {
  window.appApi = createAppApi(invokeFn, listenFn);
}

/** The engine state the window shows: Rust's, or sample data in demo mode. */
export function connectEngine(demo: boolean): void {
  if (demo) {
    startLocalEngineStore(
      buildDemoSnapshot(Date.now(), parseDemoHold(window.location.search)),
      (snapshot, command) => applyDemoCommand(snapshot, command, Date.now()),
    );
    startLocalActivityFeed(buildDemoActivity(Date.now()));
  } else {
    startEngineStore(invokeFn, listenFn);
    startActivityFeed(window.appApi.activity);
  }
}
