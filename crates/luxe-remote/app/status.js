// @ts-check
// The status line under the composer: the bar's facts (on the left the pull request, the plan and
// the change count; on the right context, cost, the turn's tokens, thinking, model) as the host
// words them and cuts them into slabs, so they read as the TUI's do. The host fits them to the cells
// the line has, dropping what the bar drops first, so a phone keeps one row; a tap opens the details
// sheet with the rest.

import { batch, signal } from "@preact/signals";
import { useLayoutEffect, useRef, useState } from "preact/hooks";
import { MODES } from "./details.js";
import { html } from "./html.js";
import { useRendered } from "./render.js";

/** @import { Signal } from "@preact/signals" */
/** @import { Frame } from "./connection.js" */
/**
 * The running turn's clock, by this page's time: when it started (0 when no turn is known), the
 * waits on a person already over, and when the open one began. Time waiting on an answer isn't the
 * turn's, as in the TUI's timer.
 * @typedef {{ started: number, waited: number, since: number, prompts: string[] }} TurnClock
 */
/** @typedef {{ facts: Signal<Record<string, any>>, mode: Signal<string>, clock: Signal<TurnClock> }} State */

/** @type {TurnClock} */
export const NO_TURN = Object.freeze({ started: 0, waited: 0, since: 0, prompts: [] });

/**
 * Nothing reported yet, and the function that folds frames into what is. A page that joins
 * mid-turn hears `turn_running` with how long the turn has run, and counts from the turn's start
 * rather than from the join.
 */
export function createStatus() {
  /** @type {State} */
  const state = { facts: signal({}), mode: signal(""), clock: signal(NO_TURN) };
  /** @param {Frame} frame */
  const fold = (frame) => batch(() => apply(state, frame));
  return { facts: state.facts, mode: state.mode, clock: state.clock, apply: fold };
}

/**
 * How long the turn on `clock` has run at `now`, waits left out; `null` with no turn known.
 * @param {TurnClock} clock @param {number} now
 */
export function turnElapsed(clock, now) {
  if (!clock.started) return null;
  const open = clock.since ? now - clock.since : 0;
  return Math.max(0, now - clock.started - clock.waited - open);
}

/**
 * `clock` once the frame `kind` is folded in at `now`.
 * @param {TurnClock} clock @param {string} kind @param {any} content @param {number} now
 * @returns {TurnClock}
 */
export function nextClock(clock, kind, content, now) {
  switch (kind) {
    case "turn_started": return { ...NO_TURN, started: now };
    // the host's figure already leaves out the waits so far
    case "turn_running": return { ...clock, started: now - content.elapsed_ms, waited: 0, since: clock.prompts.length ? now : 0 };
    case "turn_ended": case "session_loaded": return NO_TURN;
    case "permission_requested": case "question_asked":
      if (!clock.started) return clock;
      return { ...clock, prompts: [...clock.prompts, content.id], since: clock.since || now };
    case "prompt_closed": return closedPrompt(clock, content.id, now);
  }
  return clock;
}

/** The wait ends when the last prompt open on it does. @param {TurnClock} clock @param {string} id @param {number} now */
function closedPrompt(clock, id, now) {
  if (!clock.prompts.includes(id)) return clock;
  const prompts = clock.prompts.filter((open) => open !== id);
  if (prompts.length) return { ...clock, prompts };
  return { ...clock, prompts, since: 0, waited: clock.waited + (now - clock.since) };
}

/** @param {State} state @param {Frame} frame */
function apply(state, { kind, content }) {
  const clock = nextClock(state.clock.value, kind, content, Date.now());
  if (clock !== state.clock.value) state.clock.value = clock;
  switch (kind) {
    case "state_changed":
      state.mode.value = content.mode ?? "";
      return update(state, { model: content.model, thinking: content.thinking });
    case "context_usage": return update(state, { context: content });
    case "plan_usage": return update(state, { plan: content });
    // the total is all the line shows; the breakdown would only make every request longer
    case "session_usage": return update(state, { session: { total: content.total } });
    case "turn_started": return update(state, { turn: undefined });
    case "turn_usage": return update(state, { turn: addedUsage(state.facts.value.turn, content) });
  }
}

/**
 * The turn's tokens with one more call's added: the bar shows the turn's, and each frame is one
 * provider call, so a turn that runs twenty tools sends twenty.
 * @param {{ prompt: number, completion: number, cache_read: number } | undefined} turn
 * @param {Record<string, any>} call
 */
export function addedUsage(turn = { prompt: 0, completion: 0, cache_read: 0 }, call) {
  return {
    prompt: turn.prompt + (call.prompt_tokens ?? 0),
    completion: turn.completion + (call.completion_tokens ?? 0),
    cache_read: turn.cache_read + (call.cache_read_tokens ?? 0),
  };
}

/** @param {State} state @param {Record<string, any>} changed */
function update(state, changed) {
  state.facts.value = { ...state.facts.value, ...changed };
}

/** The frame that switches from `mode` to the next one. @param {string} mode @returns {Frame} */
export function nextModeFrame(mode) {
  const next = MODES[(MODES.indexOf(mode) + 1) % MODES.length];
  return { kind: "set_mode", content: next };
}

/**
 * The session's facts, fitted to the line. The mode leads the row over the composer, and the
 * project and branch head the screen, so the line says none of them.
 * @param {{ facts: Record<string, any>, details: () => void }} props
 */
export function StatusLine({ facts, details }) {
  const line = useRef(/** @type {HTMLDivElement | null} */ (null));
  const cells = useCells(line);
  const rendered = useRendered({ kind: "status", ...facts, ...(cells ? { cells } : {}) }, true);
  return html`<div class="status-line" ref=${line}>
    <span class="cell-probe" aria-hidden="true">0000000000</span>
    <button type="button" class="segments" aria-label="Session details" onClick=${details}
      dangerouslySetInnerHTML=${{ __html: rendered ?? "" }}></button>
  </div>`;
}

/**
 * The cells across the line, as the bar counts its width: the line's width over one cell's,
 * measured from ten of them so a fractional advance doesn't round away.
 * @param {{ current: HTMLElement | null }} line
 */
function useCells(line) {
  const [cells, setCells] = useState(0);
  useLayoutEffect(() => {
    const element = line.current;
    const probe = element?.querySelector(".cell-probe");
    if (!element || !probe || typeof ResizeObserver === "undefined") return;
    const measure = () => setCells(cellsAcross(element.clientWidth, probe.getBoundingClientRect().width / 10));
    const watcher = new ResizeObserver(measure);
    watcher.observe(element);
    measure();
    return () => watcher.disconnect();
  }, []);
  return cells;
}

/** Whole cells in `width`; none while there's nothing to measure. @param {number} width @param {number} cell */
export function cellsAcross(width, cell) {
  return cell > 0 ? Math.floor(width / cell) : 0;
}

/**
 * The mode behind the mark the TUI's composer title gives it, drawn by the host; the bare name
 * until it is. A tap switches to the next mode.
 * @param {{ mode: string, send: (frame: Frame) => boolean }} props
 */
export function ModeButton({ mode, send }) {
  const rendered = useRendered({ kind: "mode_name", mode }, true);
  const label = rendered ? { dangerouslySetInnerHTML: { __html: rendered } } : { children: mode };
  return html`<button type="button" class=${`mode mode-${mode}`} aria-label=${`Mode: ${mode}, tap to switch`}
    onClick=${() => send(nextModeFrame(mode))} ...${label} />`;
}
