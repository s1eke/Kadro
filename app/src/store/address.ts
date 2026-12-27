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

const ADDRESS = /^[a-z][a-z0-9+.-]*:\/\/\S+$/i;

export const isAddress = (text: string) => ADDRESS.test(text);

/** An address as the core reads it: `webdav:` and its kin are HTTP under other names. */
export const readAddress = (address: string): URL | null =>
  URL.parse(address.trim().replace(/^(?:web)?dav(s?):/i, "http$1:"));

/** The folder that what is at `address` lies in. */
export function folderAt(address: string): string | null {
  const url = readAddress(address);
  return url && /^https?:$/.test(url.protocol) ? url.origin + url.pathname.replace(/[^/]*$/, "") : null;
}

/** What stands at the end of an address: mostly the name of a file. */
export function nameAt(address: string): string {
  const name = /([^/?#]+)\/?(?:[?#].*)?$/.exec(address)?.[1] ?? address;
  try {
    return decodeURIComponent(name);
  } catch {
    // A `%` that stands for itself.
    return name;
  }
}
