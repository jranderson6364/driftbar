// The card window's events (T26). Not backend commands (those stay in $lib/ipc/glance.ts, frozen by T23): window to
// window messages, plus the card's "painted" report that card.rs listens for. Names and payloads match card.rs.
//
//   card.rs → card  "card-kind"     { seq, kind }      render this card (the window is still hidden)
//   card → card.rs  "card-painted"  { seq, height }    painted at this height (logical px): place, clip, show
//   card → dock     "card-pointer"  { inside }         the pointer entered or left the card
//   card.rs → dock  "card-hidden"   (none)             the card was hidden by something else (Alt+F4)
import { emit, emitTo, listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { CardKind } from "$lib/ipc/glance";

export const CARD_KIND = "card-kind";
export const CARD_PAINTED = "card-painted";
export const CARD_POINTER = "card-pointer";
export const CARD_HIDDEN = "card-hidden";

export type CardKindEvent = { seq: number; kind: CardKind };

export function onCardKind(cb: (e: CardKindEvent) => void): Promise<UnlistenFn> {
  return listen<CardKindEvent>(CARD_KIND, (e) => cb(e.payload));
}

export function cardPainted(seq: number, height: number): Promise<void> {
  return emit(CARD_PAINTED, { seq, height });
}

export function cardPointer(inside: boolean): Promise<void> {
  return emitTo("dock", CARD_POINTER, { inside });
}

export function onCardPointer(cb: (inside: boolean) => void): Promise<UnlistenFn> {
  return listen<{ inside: boolean }>(CARD_POINTER, (e) => cb(e.payload.inside));
}

export function onCardHidden(cb: () => void): Promise<UnlistenFn> {
  return listen(CARD_HIDDEN, () => cb());
}
