// The forms anything may open. The shell shows them (`shell/Forms.tsx`).
import type { Playlist, Source } from "kadro-native";
import { signal } from "nsh";

export interface NameAsk {
  title: string;
  action: string;
  value: string;
  answer: (name: string | null) => void;
}

export const nameAsk = signal<NameAsk | null>(null);

/** Asks for a name. `null` when the user thought better of it. */
export function askName(ask: Omit<NameAsk, "answer">): Promise<string | null> {
  nameAsk()?.answer(null);
  return new Promise((answer) => nameAsk.set({ ...ask, answer }));
}

/** The form for a server: a new one, at `address`, or `server` to change. `then` goes on with what its login had held up. */
export const serverAsk = signal<{ server?: Source; address?: string; then?: () => void } | null>(null);

/** The form for an address to play, or to put on `list`. */
export const addressAsk = signal<{ list?: Playlist } | null>(null);
