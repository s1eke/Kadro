/** A rectangle in the player's page, in points. */
export interface Box {
  left: number;
  top: number;
  width: number;
  height: number;
}

type Size = Pick<Box, "width" | "height">;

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

/** What of a picture there is to see. */
export function seen(picture: Box, room: Size): Box {
  const [left, top] = [Math.max(0, picture.left), Math.max(0, picture.top)];
  return { left, top, width: Math.min(room.width, picture.width), height: Math.min(room.height, picture.height) };
}
