/**
 * An address the way it was meant. A Chinese keyboard leaves `：／。` where an address has `:/.`. Further on they may
 * be part of a name, so there only the slashes are looked at, and only if the first one was typed that way.
 */
export function tidyAddress(text: string): string {
  const typed = text.trim();
  const head = /^(?:[^/／]*[/／]{2})?[^/／]*/.exec(typed)![0];
  const rest = typed.slice(head.length);
  return (
    head.normalize("NFKC").replaceAll("。", ".") + (rest.startsWith("／") ? rest.replaceAll("／", "/") : rest)
  );
}
