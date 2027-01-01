/** A rectangle in the player's page, in points. */
export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

type Size = Pick<Box, "width" | "height">;

/** How large something is that may not say so. */
export const sizeOf = (of: { [side in keyof Size]: number | null } | null | undefined): Size | null =>
  of?.width && of.height ? { width: of.width, height: of.height } : null;

/** Where a picture of this size stands in `room`: whole, and as large as it goes. `filling`, it leaves no room empty. */
export function fitted(size: Size, room: Size, filling = false): Box {
  const scales = [room.width / size.width, room.height / size.height];
  const scale = filling ? Math.max(...scales) : Math.min(...scales);
  const width = Math.round(size.width * scale);
  const height = Math.round(size.height * scale);
  return {
    left: Math.round((room.width - width) / 2),
    top: Math.round((room.height - height) / 2),
    width,
    height,
  };
}

/** A box that leaves room for this picture alone, by its padding, and holds all ways a picture from the page can take. */
export function around(picture: Box, room: Size) {
  const [left, top] = [Math.min(-room.width, picture.left), Math.min(-room.height, picture.top)];
  const [right, bottom] = [picture.left + picture.width, picture.top + picture.height];
  const width = Math.max(2 * room.width, right) - left;
  const height = Math.max(2 * room.height, bottom) - top;
  return {
    left,
    top,
    width,
    height,
    paddingLeft: picture.left - left,
    paddingTop: picture.top - top,
    paddingRight: left + width - right,
    paddingBottom: top + height - bottom,
  };
}

/** What of a picture there is to see. */
export function seen(picture: Box, room: Size): Box {
  const [left, top] = [Math.max(0, picture.left), Math.max(0, picture.top)];
  return { left, top, width: Math.min(room.width, picture.width), height: Math.min(room.height, picture.height) };
}
