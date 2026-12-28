'use client';

import {
  type CSSProperties,
  type KeyboardEvent,
  type PointerEvent,
  useCallback,
  useEffect,
  useRef,
  useState,
} from 'react';
import { Check, MousePointer2, Scissors } from 'lucide-react';

import { ReportPage } from '@/components/report-page';
import {
  type Desk,
  type ToolId,
  PAGES,
  PILE_X,
  fileOf,
  freshDesk,
  inPile,
  pageOrder,
  rangesOf,
  requestOf,
  slots,
  spotOf,
  stampSize,
  wordOf,
} from '@/lib/desk';

const TOOLS: { id: ToolId; label: string }[] = [
  { id: 'merge', label: 'Merge' },
  { id: 'split', label: 'Split' },
  { id: 'reorder', label: 'Reorder' },
  { id: 'rotate', label: 'Rotate' },
  { id: 'watermark', label: 'Watermark' },
  { id: 'page-numbers', label: 'Page numbers' },
];

interface Point {
  x: number;
  y: number;
}

interface Drag extends Point {
  page: number;
  /** From the pointer to the centre of what it holds. */
  dx: number;
  dy: number;
}

const placeOf = ({ x, y, turn, size }: { x: number; y: number; turn: number; size: number }) =>
  `translate(-50%, -50%) translate3d(${x.toFixed(3)}cqw, ${y.toFixed(3)}cqh, 0) rotate(${turn.toFixed(2)}deg) scale(${size.toFixed(4)})`;

const move = (order: number[], page: number, place: number) => {
  const rest = order.filter((other) => other !== page);
  return [...rest.slice(0, place), page, ...rest.slice(place)];
};

const nearest = (point: Point, narrow: boolean) => {
  const all = slots([], narrow).map((slot) =>
    Math.hypot(slot.x - point.x, narrow ? slot.y - point.y : 0),
  );
  return all.indexOf(Math.min(...all));
};

const isStill = () => window.matchMedia('(prefers-reduced-motion: reduce)').matches;
const isNarrow = () => window.matchMedia('(max-width: 639px)').matches;

/** Six pages you can work on by hand, and the API request that does the same. */
export function Workbench() {
  const [desk, setDesk] = useState(() => freshDesk('merge'));
  const [narrow, setNarrow] = useState(false);
  const [visible, setVisible] = useState(false);
  // The demo hand plays each tool in turn until someone picks one.
  const [chosen, setChosen] = useState(false);
  const [busy, setBusy] = useState(false);
  const [round, setRound] = useState(0);

  const stage = useRef<HTMLDivElement>(null);
  const hand = useRef<HTMLDivElement>(null);
  const sheets = useRef<(HTMLButtonElement | null)[]>([]);
  const live = useRef({ desk, narrow });
  const drag = useRef<Drag | null>(null);
  const pointer = useRef<Point | null>(null);
  const ghost = useRef({ x: 50, y: 120, tx: 50, ty: 120, on: false, down: false });
  const thumps = useRef<{ page: number; at: number }[]>([]);
  const press = useRef<(Point & { page: number; moved: boolean }) | null>(null);

  const { tool } = desk;
  const request = requestOf(desk);

  useEffect(() => {
    live.current = { desk, narrow };
  }, [desk, narrow]);

  useEffect(() => {
    const query = window.matchMedia('(max-width: 639px)');
    const update = () => setNarrow(query.matches);
    update();
    query.addEventListener('change', update);
    const observer = new IntersectionObserver(([entry]) => setVisible(entry!.isIntersecting), {
      threshold: 0.35,
    });
    observer.observe(stage.current!);
    return () => {
      query.removeEventListener('change', update);
      observer.disconnect();
    };
  }, []);

  /** What a click on a page does. The point is inside the page, from 0 to 1. */
  const act = useCallback((page: number, at: Point = { x: 0.5, y: 0.9 }) => {
    const { tool: now, from } = live.current.desk;
    if (now === 'watermark' || now === 'page-numbers') {
      // The first page is hit, then its neighbours, outwards.
      const start = performance.now();
      thumps.current = PAGES.map((other) => ({
        page: other,
        at: start + Math.abs(other - page) * 75,
      }));
    }
    setDesk((old) => {
      switch (old.tool) {
        case 'merge':
          return { ...old, merged: old.merged ? null : [0, 1] };
        case 'split':
          return cut(old, Math.min(5, Math.max(1, page + (at.x > 0.5 ? 1 : 0))));
        case 'rotate':
          return {
            ...old,
            turned: old.turned.includes(page)
              ? old.turned.filter((other) => other !== page)
              : [...old.turned, page],
          };
        case 'watermark':
          return { ...old, from: from === null ? page : null };
        case 'page-numbers': {
          const third = (value: number) => Math.min(2, Math.max(0, Math.floor(value * 3)));
          const position = `${['top', 'middle', 'bottom'][third(at.y)]}-${['left', 'center', 'right'][third(at.x)]}`;
          return { ...old, from: page, position };
        }
        default:
          return old;
      }
    });
  }, []);

  /** Moves whatever is held, and lets the other pages make room. */
  const carry = (point: Point) => {
    const held = drag.current;
    if (!held) return;
    held.x = point.x;
    held.y = point.y;
    const now = live.current;
    if (now.desk.tool !== 'reorder') return;
    const place = nearest({ x: point.x + held.dx, y: point.y + held.dy }, now.narrow);
    if (now.desk.order.indexOf(held.page) !== place) {
      const order = move(now.desk.order, held.page, place);
      now.desk = { ...now.desk, order };
      setDesk((old) => ({ ...old, order }));
    }
  };

  const drop = () => {
    const held = drag.current;
    drag.current = null;
    if (!held || live.current.desk.tool !== 'merge') return;
    const file = fileOf(held.page);
    const other = PILE_X[1 - file]!;
    const x = held.x + held.dx;
    // The file left of the other one goes first.
    if (Math.abs(x - other) < 27) {
      setDesk((old) => ({ ...old, merged: x < other ? [file, 1 - file] : [1 - file, file] }));
    }
  };

  const grab = (page: number, point: Point) => {
    const now = live.current;
    if (now.desk.tool === 'merge') {
      if (now.desk.merged) return;
      drag.current = { ...point, page, dx: PILE_X[fileOf(page)]! - point.x, dy: 47 - point.y };
    } else if (now.desk.tool === 'reorder') {
      const spot = spotOf(now.desk, page, now.narrow);
      drag.current = { ...point, page, dx: spot.x - point.x, dy: spot.y - point.y };
    }
  };

  // Every page is on a spring, so it can be caught, thrown and interrupted at any time.
  useEffect(() => {
    if (!visible) return;
    const still = isStill();
    const bodies = PAGES.map((page) => {
      const spot = spotOf(live.current.desk, page, live.current.narrow);
      return { ...spot, vx: 0, vy: 0, vt: 0, vs: 0, lift: 0 };
    });
    let last = performance.now();
    let frame = 0;

    const tick = (now: number) => {
      const step = Math.min(0.034, (now - last) / 1000) / 2;
      last = now;
      const { desk: current, narrow: small } = live.current;
      const held = drag.current;
      const hover = pointer.current ?? (ghost.current.on ? ghost.current : null);

      PAGES.forEach((page, index) => {
        const body = bodies[page]!;
        const spot = spotOf(current, page, small);
        const isHeld =
          held !== null &&
          (held.page === page || (current.tool === 'merge' && fileOf(held.page) === fileOf(page)));
        let stiff = 150 - index * 9;
        let lift = 0;
        if (isHeld) {
          const pile = current.tool === 'merge' ? inPile(page) : { x: 0, y: 0, turn: 0 };
          spot.x = held.x + held.dx + pile.x;
          spot.y = held.y + held.dy + pile.y - 3;
          spot.turn = pile.turn + Math.max(-16, Math.min(16, body.vx * 0.1));
          spot.size *= 1.07;
          stiff = 520 - (page % 3) * 130;
          lift = 1;
        } else if (hover && !held && current.tool !== 'split') {
          // Pages near the pointer rise to meet it.
          const reach = small ? 26 : 19;
          const away =
            Math.hypot(body.x - hover.x, (body.y - hover.y) * (small ? 0.9 : 0.2)) / reach;
          const near = Math.max(0, 1 - away) ** 1.4;
          spot.y -= near * (small ? 1.4 : 4);
          spot.size *= 1 + near * 0.075;
          lift = near * 0.6;
        }
        if (still) {
          Object.assign(body, spot, { lift });
        } else {
          for (let pass = 0; pass < 2; pass++) {
            const drain = 2 * Math.sqrt(stiff) * 0.74;
            body.vx += ((spot.x - body.x) * stiff - body.vx * drain) * step;
            body.vy += ((spot.y - body.y) * stiff - body.vy * drain) * step;
            body.vt += ((spot.turn - body.turn) * stiff - body.vt * drain) * step;
            body.vs += ((spot.size - body.size) * 260 - body.vs * 17) * step;
            body.x += body.vx * step;
            body.y += body.vy * step;
            body.turn += body.vt * step;
            body.size += body.vs * step;
          }
          const travel = Math.min(1, Math.hypot(body.vx, body.vy) / 90);
          body.lift += (Math.max(lift, travel) - body.lift) * 0.2;
        }
        const sheet = sheets.current[page];
        if (!sheet) return;
        sheet.style.transform = placeOf(body);
        sheet.style.zIndex = String(isHeld ? 20 + spot.z : spot.z + Math.round(body.lift * 6));
      });

      if (!still) {
        thumps.current = thumps.current.filter(({ page, at }) => {
          if (now < at) return true;
          bodies[page]!.vs -= 1.7;
          bodies[page]!.vt += page % 2 ? 26 : -26;
          return false;
        });
      }

      const g = ghost.current;
      g.x += (g.tx - g.x) * 0.11;
      g.y += (g.ty - g.y) * 0.11;
      if (hand.current) {
        hand.current.style.transform = `translate3d(${g.x}cqw, ${g.y}cqh, 0) scale(${g.down ? 0.84 : 1})`;
        hand.current.style.opacity = g.on ? '1' : '0';
      }
      if (g.on && g.down) carry(g);
      frame = requestAnimationFrame(tick);
    };
    frame = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(frame);
  }, [visible]);

  // The demo hand.
  useEffect(() => {
    if (!visible || busy) return;
    const g = ghost.current;
    const timers: ReturnType<typeof setTimeout>[] = [];
    const at = (time: number, run: () => void) => timers.push(setTimeout(run, time));

    if (isStill()) {
      // No moving hand: show the finished job.
      at(500, () => {
        if (tool === 'split') setDesk((old) => cut(old, 3));
        else if (tool === 'reorder') setDesk((old) => ({ ...old, order: move(old.order, 1, 3) }));
        else if (tool === 'rotate') setDesk((old) => ({ ...old, turned: [2, 4] }));
        else act(tool === 'merge' ? 0 : 2);
      });
      return () => timers.forEach(clearTimeout);
    }

    const small = isNarrow();
    const place = slots([], small);
    const go = (x: number, y: number) => {
      g.tx = x;
      g.ty = y;
    };
    const tap = (time: number, run: () => void) => {
      at(time, () => (g.down = true));
      at(time + 130, () => {
        g.down = false;
        run();
      });
    };
    const haul = (time: number, page: number, x: number, y: number) => {
      at(time, () => {
        g.down = true;
        grab(page, { x: g.x, y: g.y });
      });
      at(time + 220, () => go(x, y));
      at(time + 1150, () => {
        g.down = false;
        drop();
      });
    };
    const spotAt = (index: number, dx = 0, dy = 0) =>
      go(place[index]!.x + dx, place[index]!.y + dy);

    at(250, () => (g.on = true));
    let end = 4600;
    if (tool === 'merge') {
      at(300, () => go(PILE_X[1]!, 58));
      haul(1150, 3, 40, 56);
    } else if (tool === 'split') {
      const gap = (after: number) =>
        small && after === 3
          ? go(50, 50)
          : go((place[after - 1]!.x + place[after]!.x) / 2, place[after]!.y + 6);
      at(300, () => gap(3));
      tap(1150, () => setDesk((old) => cut(old, 3)));
      at(1900, () => gap(5));
      tap(2700, () => setDesk((old) => cut(old, 5)));
      end = 5400;
    } else if (tool === 'reorder') {
      at(300, () => spotAt(1, 1, 8));
      haul(1050, 1, place[4]!.x + 1, place[4]!.y + 8);
      at(2700, () => spotAt(0, 1, 8));
      haul(3350, 0, place[2]!.x + 1, place[2]!.y + 8);
      end = 6600;
    } else if (tool === 'rotate') {
      at(300, () => spotAt(2, 2, 8));
      tap(1050, () => act(2));
      at(1500, () => spotAt(4, 2, 8));
      tap(2250, () => act(4));
      end = 5000;
    } else if (tool === 'watermark') {
      at(300, () => spotAt(2, 1, 4));
      tap(1150, () => act(2));
    } else {
      at(300, () => spotAt(1, 0, small ? 14 : 26));
      tap(1150, () => act(1, { x: 0.5, y: 0.9 }));
    }
    at(end - 1500, () => go(place[small ? 4 : 3]!.x, 118));
    at(end - 900, () => (g.on = false));
    if (!chosen) {
      at(end, () => {
        const next = TOOLS[(TOOLS.findIndex((item) => item.id === tool) + 1) % TOOLS.length]!;
        setDesk(freshDesk(next.id));
        setRound((value) => value + 1);
      });
    }
    return () => {
      timers.forEach(clearTimeout);
      if (g.down) drag.current = null;
      g.on = false;
      g.down = false;
    };
    // `round` restarts the hand when a tool begins again.
  }, [visible, busy, tool, chosen, round, act]);

  const select = (id: ToolId) => {
    setChosen(true);
    setBusy(false);
    drag.current = null;
    setDesk(freshDesk(id, desk.word));
    setRound(round + 1);
  };

  const pointOf = (event: PointerEvent): Point => {
    const box = stage.current!.getBoundingClientRect();
    return {
      x: ((event.clientX - box.left) / box.width) * 100,
      y: ((event.clientY - box.top) / box.height) * 100,
    };
  };

  const onDown = (event: PointerEvent, page: number) => {
    if (event.button !== 0) return;
    setBusy(true);
    setChosen(true);
    event.currentTarget.setPointerCapture(event.pointerId);
    press.current = { ...pointOf(event), page, moved: false };
  };

  const onMove = (event: PointerEvent) => {
    const point = pointOf(event);
    if (event.pointerType === 'mouse') pointer.current = point;
    const start = press.current;
    if (!start) return;
    if (!start.moved && Math.hypot(point.x - start.x, (point.y - start.y) * 0.4) > 0.8) {
      start.moved = true;
      grab(start.page, start);
    }
    if (start.moved) carry(point);
  };

  const onUp = () => {
    drop();
    // The click that follows a drag is not a tap.
    setTimeout(() => (press.current = null));
  };

  const onKey = (event: KeyboardEvent, page: number) => {
    const by = event.key === 'ArrowRight' ? 1 : event.key === 'ArrowLeft' ? -1 : 0;
    if (tool !== 'reorder' || !by) return;
    event.preventDefault();
    setBusy(true);
    setChosen(true);
    setDesk({
      ...desk,
      order: move(desk.order, page, Math.max(0, Math.min(5, desk.order.indexOf(page) + by))),
    });
  };

  const places = slots(desk.cuts, narrow);
  const order = pageOrder(desk);
  const applied = desk.from !== null;
  const options = JSON.stringify(request.options);

  return (
    <div className="desk" data-tool={tool}>
      <div role="group" aria-label="Pick a tool" className="desk-tools">
        {TOOLS.map((item) => (
          <button
            key={item.id}
            type="button"
            aria-pressed={item.id === tool}
            onClick={() => select(item.id)}
            className="segment"
          >
            {item.label}
          </button>
        ))}
      </div>

      <div
        ref={stage}
        className="desk-stage"
        onPointerEnter={(event) => event.pointerType === 'mouse' && setBusy(true)}
        onPointerMove={onMove}
        onPointerLeave={() => {
          pointer.current = null;
          if (!chosen) {
            setBusy(false);
            setDesk(freshDesk(tool));
          }
        }}
      >
        {PAGES.map((page) => (
          <button
            key={page}
            ref={(node) => {
              sheets.current[page] = node;
            }}
            type="button"
            aria-label={labelOf(desk, page)}
            className="desk-page"
            style={{
              transform: placeOf(spotOf(desk, page, false)),
              zIndex: spotOf(desk, page, false).z,
            }}
            onPointerDown={(event) => onDown(event, page)}
            onPointerUp={onUp}
            onPointerCancel={onUp}
            onKeyDown={(event) => onKey(event, page)}
            onClick={(event) => {
              if (press.current?.moved) return;
              setBusy(true);
              setChosen(true);
              const box = event.currentTarget.getBoundingClientRect();
              act(
                page,
                event.detail === 0
                  ? undefined
                  : {
                      x: (event.clientX - box.left) / box.width,
                      y: (event.clientY - box.top) / box.height,
                    },
              );
            }}
          >
            <ReportPage index={page} />
            {tool === 'watermark' && (
              <span
                className="desk-stamp"
                data-on={applied}
                style={
                  {
                    fontSize: `${(stampSize(desk) / 595) * 100}cqw`,
                    '--wait': `${Math.abs(page - (desk.from ?? page)) * 75}ms`,
                  } as CSSProperties
                }
              >
                <span>{wordOf(desk)}</span>
              </span>
            )}
            {tool === 'page-numbers' && applied && (
              <span
                key={desk.position}
                className={`desk-number ${desk.position}`}
                style={{ '--wait': `${Math.abs(page - desk.from!) * 75}ms` } as CSSProperties}
              >
                {page + 1} of 6
              </span>
            )}
          </button>
        ))}

        {tool === 'split' &&
          [1, 2, 3, 4, 5].map((after) => {
            const [left, right] = [places[after - 1]!, places[after]!];
            const between = narrow && after === 3;
            return (
              <button
                key={after}
                type="button"
                aria-pressed={desk.cuts.includes(after)}
                aria-label={`Cut after page ${after}`}
                className={between ? 'desk-cut desk-cut-row' : 'desk-cut'}
                style={{
                  left: between ? '50%' : `${(left.x + right.x) / 2}%`,
                  top: between ? '50%' : `${left.y}%`,
                }}
                onClick={() => {
                  setBusy(true);
                  setChosen(true);
                  setDesk(cut(desk, after));
                }}
              >
                <Scissors aria-hidden />
              </button>
            );
          })}

        {!narrow &&
          tool === 'split' &&
          desk.cuts.length > 0 &&
          rangesOf(desk.cuts).map((range) => {
            const [start, end = start] = range.split('-').map(Number) as [number, number?];
            return (
              <span
                key={range}
                className="desk-label"
                style={{ left: `${(places[start - 1]!.x + places[end - 1]!.x) / 2}%` }}
              >
                {range}
              </span>
            );
          })}

        <div ref={hand} aria-hidden className="desk-hand">
          <MousePointer2 />
        </div>
      </div>

      <div className="desk-bar">
        <p className="desk-request">
          <span>
            <b>POST</b> {request.path}
          </span>
          <span key={request.files.join()} className="desk-new">
            {request.files.join(' ')}
          </span>
          <span key={options} className="desk-new">
            options={options}
          </span>
        </p>
        <div className="desk-status">
          {tool === 'watermark' && (
            <input
              value={desk.word}
              maxLength={12}
              aria-label="Watermark text"
              spellCheck={false}
              onFocus={() => {
                setBusy(true);
                setChosen(true);
              }}
              onChange={(event) =>
                setDesk({ ...desk, word: event.target.value.toUpperCase(), from: desk.from ?? 0 })
              }
            />
          )}
          <p aria-live={chosen ? 'polite' : 'off'} data-done={Boolean(request.result)}>
            {request.result && <Check aria-hidden />}
            {request.result || request.hint}
          </p>
        </div>
      </div>
      <span className="sr-only">Pages in order: {order.map((page) => page + 1).join(', ')}</span>
    </div>
  );
}

function cut(desk: Desk, after: number): Desk {
  const cuts = desk.cuts.includes(after)
    ? desk.cuts.filter((other) => other !== after)
    : [...desk.cuts, after];
  return { ...desk, cuts: cuts.sort() };
}

function labelOf(desk: Desk, page: number) {
  const name = `page ${page + 1}`;
  switch (desk.tool) {
    case 'merge':
      return desk.merged ? `Take the files apart, ${name}` : `Merge the files, ${name}`;
    case 'split':
      return `Cut after ${name}`;
    case 'reorder':
      return `Move ${name} with the arrow keys`;
    case 'rotate':
      return `Turn ${name}`;
    case 'watermark':
      return `Stamp every page, ${name}`;
    case 'page-numbers':
      return `Number every page, ${name}`;
  }
}
