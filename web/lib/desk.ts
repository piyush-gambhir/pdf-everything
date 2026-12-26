/** Where the six pages lie for each tool. x is in stage widths, y in stage heights, both in percent. */

export type ToolId = 'merge' | 'split' | 'reorder' | 'rotate' | 'watermark' | 'page-numbers';

export interface Desk {
  tool: ToolId;
  /** Page shown in each place, left to right. */
  order: number[];
  /** Files in the order they are sent, once merged. */
  merged: number[] | null;
  /** Places where the file is cut: 3 means after page 3. */
  cuts: number[];
  turned: number[];
  /** Page the stamp or number spread from, once applied. */
  from: number | null;
  position: string;
  word: string;
}

export interface Spot {
  x: number;
  y: number;
  turn: number;
  size: number;
  z: number;
}

export const PAGES = [0, 1, 2, 3, 4, 5];
export const FILES = ['report.pdf', 'appendix.pdf'];
export const PILE_X = [29, 71];

export const freshDesk = (tool: ToolId, word = 'DRAFT'): Desk => ({
  tool,
  order: PAGES,
  merged: null,
  cuts: [],
  turned: [],
  from: null,
  position: 'bottom-center',
  word,
});

export const fileOf = (page: number) => (page < 3 ? 0 : 1);

/** Offset of a page inside its fanned pile. */
export const inPile = (page: number) => ({
  x: ((page % 3) - 1) * 3.4,
  y: Math.abs((page % 3) - 1) * 1.6,
  turn: ((page % 3) - 1) * 6 + (page < 3 ? -2 : 2),
});

export const pageOrder = (desk: Desk) =>
  desk.merged ? desk.merged.flatMap((file) => [0, 1, 2].map((page) => page + file * 3)) : desk.order;

/** Centres of one row of pages. Cut places get a wide gap, and the rest close up to make room. */
function row(count: number, width: number, gap: number, cuts: number[]) {
  const room = 95 - count * width;
  const wide = cuts.length ? Math.min(5.5, room / cuts.length) : 0;
  const plain = count - 1 - cuts.length;
  const tight = plain ? Math.min(gap, (room - wide * cuts.length) / plain) : 0;
  const total = count * width + wide * cuts.length + tight * plain;
  let x = 50 - total / 2 + width / 2;
  return Array.from({ length: count }, (_, index) => {
    if (index) x += width + (cuts.includes(index) ? wide : tight);
    return x;
  });
}

export function slots(cuts: number[], narrow: boolean) {
  if (!narrow) return row(6, 14.2, 1.7, cuts).map((x) => ({ x, y: 47 }));
  const apart = cuts.includes(3) ? 1.8 : 0;
  return [
    ...row(3, 26, 4, cuts.filter((cut) => cut < 3)).map((x) => ({ x, y: 26.5 - apart })),
    ...row(3, 26, 4, cuts.filter((cut) => cut > 3).map((cut) => cut - 3)).map((x) => ({ x, y: 73.5 + apart })),
  ];
}

export function spotOf(desk: Desk, page: number, narrow: boolean): Spot {
  if (desk.tool === 'merge' && !desk.merged) {
    const pile = inPile(page);
    return { x: PILE_X[fileOf(page)]! + pile.x, y: 47 + pile.y, turn: pile.turn, size: 1.12, z: 3 - (page % 3) };
  }
  const place = pageOrder(desk).indexOf(page);
  const turned = desk.turned.includes(page);
  // A sideways page shrinks to stay in its place.
  return { ...slots(desk.cuts, narrow)[place]!, turn: turned ? 90 : 0, size: turned ? 0.735 : 1, z: 1 };
}

export function rangesOf(cuts: number[]) {
  const ends = [...cuts, 6];
  return ends.map((end, index) => {
    const start = (ends[index - 1] ?? 0) + 1;
    return start === end ? `${end}` : `${start}-${end}`;
  });
}

const count = ['', 'One', 'Two', 'Three', 'Four', 'Five', 'Six'];

export function requestOf(desk: Desk) {
  const file = [`file=${FILES[0]}`];
  const pages = [...desk.turned].sort().map((page) => page + 1);
  switch (desk.tool) {
    case 'merge':
      return {
        path: '/api/v1/organize/merge',
        files: (desk.merged ?? [0, 1]).map((index) => `files=${FILES[index]}`),
        options: {},
        hint: 'Drag one file onto the other',
        result: desk.merged && 'One PDF, 6 pages',
      };
    case 'split':
      return {
        path: '/api/v1/organize/split',
        files: file,
        options: { mode: 'ranges', ranges: rangesOf(desk.cuts) },
        hint: 'Click between two pages to cut',
        result: desk.cuts.length > 0 && `${count[desk.cuts.length + 1]} PDFs`,
      };
    case 'reorder':
      return {
        path: '/api/v1/organize/reorder',
        files: file,
        options: { order: desk.order.map((page) => page + 1) },
        hint: 'Drag a page to a new place',
        result: desk.order.some((page, place) => page !== place) && '6 pages in a new order',
      };
    case 'rotate':
      return {
        path: '/api/v1/organize/rotate',
        files: file,
        options: { angle: 90, ...(pages.length > 0 && { pages: pages.join(',') }) },
        hint: 'Click the pages to turn',
        result: pages.length > 0 && `${count[pages.length]} ${pages.length === 1 ? 'page' : 'pages'} turned`,
      };
    case 'watermark':
      return {
        path: '/api/v1/edit/watermark',
        files: file,
        options: { text: wordOf(desk), fontSize: stampSize(desk), rotation: 45, opacity: 0.6 },
        hint: 'Type a word, then click a page',
        result: desk.from !== null && 'Stamped on 6 pages',
      };
    case 'page-numbers':
      return {
        path: '/api/v1/edit/page-numbers',
        files: file,
        options: { format: 'n_of_m', position: desk.position, fontSize: 28 },
        hint: 'Click where the number goes',
        result: desk.from !== null && 'Numbered 1 to 6',
      };
  }
}

export const wordOf = (desk: Desk) => desk.word.trim() || 'DRAFT';

/** Points, on a page 595 points wide. Long words get smaller so they fit. */
export const stampSize = (desk: Desk) => Math.min(130, Math.round(720 / wordOf(desk).length));
