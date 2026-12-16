// A selection box is measured in the page pixels of the moment the reader
// picked the sentence. The page is re-rendered at another scale whenever a
// column opens or the window resizes, so an anchor kept for later (a pinned
// note, the comment rail's leader) has to be carried to the pixels of now.

export type Box = { left: number; top: number; width: number; height: number };

/** `box`, measured when the page was drawn at `from`, in the page pixels of `to`. */
export function scaleBox(box: Box, from: number, to: number): Box {
  if (!from || !to || from === to) return box;
  const k = to / from;
  return { left: box.left * k, top: box.top * k, width: box.width * k, height: box.height * k };
}
