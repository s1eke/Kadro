// Addresses of films on the web, and of what lies in shared folders.

/** Where a file server listens when its address says nothing of it. */
const USUAL: Record<string, string> = { smb: "445", nfs: "2049" };

const SHARE = /^(smb|cifs|nfs):\/\/(.+)$/i;

/**
 * An address the way it was meant. A Chinese keyboard leaves `：／。` where an address has `:/.`. Further on they may
 * be part of a name, so there only the slashes are looked at, and only if the first one was typed that way. Shared
 * folders have the names that Windows gives them too, `\\nas\films`, where the same keyboard has a `、`.
 */
export function tidyAddress(text: string): string {
  // Windows puts quotes around a path that it copies.
  let typed = text.trim().replace(/^"(.+)"$/, "$1");
  const slash = /^([\\＼、])\1(?![\\＼、])/.exec(typed)?.[1];
  if (slash) typed = `smb://${typed.slice(2).replaceAll(slash, "/")}`;
  const head = /^(?:[^/／]*[/／]{2})?[^/／]*/.exec(typed)![0];
  const rest = typed.slice(head.length);
  const tidy =
    head.normalize("NFKC").replaceAll("。", ".") + (rest.startsWith("／") ? rest.replaceAll("／", "/") : rest);
  const [, scheme, at] = SHARE.exec(tidy) ?? [];
  return (scheme && tidyShare(/^nfs$/i.test(scheme) ? "nfs" : "smb", at!)) || tidy;
}

/** An address of a file server as the core writes it. A `?` or a `#` belongs to a name there. */
function tidyShare(scheme: string, at: string): string | null {
  const url = URL.parse(`${scheme}://${at.replaceAll("?", "%3F").replaceAll("#", "%23")}`);
  if (!url?.hostname) return null;
  const login = url.username && `${url.username}${url.password && `:${url.password}`}@`;
  const port = url.port && url.port !== USUAL[scheme] ? `:${url.port}` : "";
  return `${scheme}://${login}${url.hostname.toLowerCase()}${port}${tidyPath(url.pathname)}`;
}

/** The path of an address, always written the same way: one film has one address. */
export function tidyPath(path: string): string {
  const names = path.split("/").filter(Boolean);
  return names.map((name) => `/${tidyName(name)}`).join("") + (path.endsWith("/") || !names.length ? "/" : "");
}

/** The bytes of a name that are no text stay as they are. */
const tidyName = (name: string) =>
  name.replace(/%([0-9a-f]{2})|%|[^%]+/gi, (part, byte?: string) => {
    const code = byte ? parseInt(byte, 16) : 0;
    return code > 127 ? part.toUpperCase() : encodeURIComponent(code ? String.fromCharCode(code) : part);
  });

const ADDRESS = /^(?:file:\/\/\/|[a-z][a-z0-9+.-]*:\/\/[^\s/])\S*$/i;

export const isAddress = (text: string) => ADDRESS.test(text);

/** Whether an address is one of a file server, which tells what is in its folders. */
export const isShare = (address: string) => /^(?:smb|nfs):\/\//i.test(address);

/** An address as the core reads it: `webdav:` and its kin are HTTP under other names. */
export const readAddress = (address: string): URL | null =>
  URL.parse(address.trim().replace(/^(?:web)?dav(s?):/i, "http$1:"));

/** The address of the server for what is at `address`: the shared folder it is in, or on the web the folder it lies in. */
export function serverAt(address: string): string | null {
  const url = readAddress(address);
  if (!url || !/^(?:https?|smb|nfs):$/.test(url.protocol)) return null;
  const share = url.protocol === "smb:" ? /^\/[^/]+\// : /^.*\//;
  return `${url.protocol}//${url.host}${share.exec(url.pathname)?.[0] ?? "/"}`;
}

/** A name as people read it. */
export const decoded = (name: string) => {
  try {
    return decodeURIComponent(name);
  } catch {
    // A `%` that stands for itself.
    return name;
  }
};

/** What stands at the end of an address: mostly the name of a file. */
export const nameAt = (address: string) => decoded(/([^/?#]+)\/?(?:[?#].*)?$/.exec(address)?.[1] ?? address);

/** An address with its names in their own letters, as long as it still leads to the same place. */
export function plainAddress(address: string): string {
  const meant = (text: string) => {
    const url = readAddress(tidyAddress(text));
    return url && `${url.protocol}//${url.host}${tidyPath(url.pathname)}${url.search}`;
  };
  const plain = address.split("/").map(decoded).join("/");
  const place = meant(address);
  return place && meant(plain) === place ? plain : address;
}

/** The login in an address, and the address without it. */
export function splitLogin(address: string): { address: string; user: string; password: string } | null {
  const url = readAddress(address);
  if (!url?.username) return null;
  return {
    address: address.replace(/^([a-z][a-z0-9+.-]*:\/\/)[^/@]*@/i, "$1"),
    user: decoded(url.username),
    password: decoded(url.password),
  };
}
