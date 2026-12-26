'use client';

import {
  type CSSProperties,
  type PointerEvent,
  type ReactNode,
  useEffect,
  useRef,
  useState,
} from 'react';

import { ReportPage } from '@/components/report-page';
import { consoleToolUrl } from '@/lib/links';

const STEPS = [
  {
    id: 'merge',
    verb: 'Merge',
    color: '#ff7350',
    text: 'Six loose pages in. One PDF out, in the order you gave.',
    endpoint: 'organize/merge',
  },
  {
    id: 'reorder',
    verb: 'Reorder',
    color: '#ffc83d',
    text: 'Page 4 belongs after the cover. Say so, and it moves.',
    endpoint: 'organize/reorder',
  },
  {
    id: 'rotate',
    verb: 'Rotate',
    color: '#6f9cff',
    text: 'Someone scanned two pages sideways. Turn just those.',
    endpoint: 'organize/rotate',
  },
  {
    id: 'watermark',
    verb: 'Stamp',
    color: '#17181c',
    dark: true,
    text: 'Any word, any angle, on every page or only some.',
    endpoint: 'edit/watermark',
  },
  {
    id: 'page-numbers',
    verb: 'Number',
    color: '#4fd68c',
    text: 'Four formats, nine positions, starting wherever you like.',
    endpoint: 'edit/page-numbers',
  },
  {
    id: 'split',
    verb: 'Split',
    color: '#bb9bff',
    text: 'Cut it by page range, or get one file per page.',
    endpoint: 'organize/split',
  },
] as const;

const PAGES = [0, 1, 2, 3, 4, 5];
const NEW_ORDER = [0, 2, 3, 1, 4, 5]; // The slot each page moves to when page 4 goes after the cover.
const SCREENS_PER_STEP = 1.15;

interface Pose {
  x: number;
  y: number;
  z: number;
  rx: number;
  ry: number;
  rz: number;
  s: number;
}

interface Stage {
  w: number;
  h: number;
  tall: boolean;
}

const clamp = (value: number, low = 0, high = 1) => Math.min(high, Math.max(low, value));
const mix = (a: number, b: number, t: number) => a + (b - a) * t;
const ease = (t: number) => (t < 0.5 ? 4 * t ** 3 : 1 - (-2 * t + 2) ** 3 / 2);
const out = (t: number) => 1 - (1 - t) ** 3;
const span = (t: number, from: number, to: number) => clamp((t - from) / (to - from));
/** Overshoots a little before it settles. */
const spring = (t: number) =>
  t <= 0 ? 0 : t >= 1 ? 1 : 1 + 2.4 * (t - 1) ** 3 + 1.4 * (t - 1) ** 2;

const LOOSE = [
  { x: -0.4, y: 0.27, rx: 24, ry: 22, rz: -17 },
  { x: -0.235, y: 0.33, rx: 30, ry: -14, rz: 9 },
  { x: -0.075, y: 0.25, rx: 18, ry: 16, rz: -7 },
  { x: 0.09, y: 0.33, rx: 28, ry: -18, rz: 12 },
  { x: 0.25, y: 0.26, rx: 20, ry: 14, rz: -11 },
  { x: 0.41, y: 0.32, rx: 26, ry: -24, rz: 16 },
];
const LOOSE_TALL = [
  { x: -0.3, y: 0.17, rx: 24, ry: 22, rz: -15 },
  { x: 0.02, y: 0.13, rx: 30, ry: -14, rz: 7 },
  { x: 0.33, y: 0.18, rx: 18, ry: 16, rz: 15 },
  { x: -0.24, y: 0.38, rx: 28, ry: -18, rz: 10 },
  { x: 0.1, y: 0.36, rx: 20, ry: 14, rz: -8 },
  { x: 0.38, y: 0.4, rx: 26, ry: -24, rz: -14 },
];

/** Where page `i` rests in step `step`. `t` runs from 0 to 1 while that step is on screen. */
function pose(step: number, i: number, t: number, { w, h, tall }: Stage): Pose {
  const middle = tall ? 0.03 * h : 0.17 * h;
  const flat = { z: (5 - i) * 7, rx: 0, ry: 0, rz: 0 };
  const cell = (columns: number, gapX: number, gapY: number) => ({
    x: ((i % columns) - (columns - 1) / 2) * gapX,
    y: middle + (Math.floor(i / columns) - (6 / columns - 1) / 2) * gapY,
  });

  switch (step) {
    case 0: {
      const spot = (tall ? LOOSE_TALL : LOOSE)[i]!;
      return {
        x: spot.x * w,
        y: spot.y * h,
        z: i * 26,
        rx: spot.rx,
        ry: spot.ry,
        rz: spot.rz,
        s: tall ? 0.56 : 0.72,
      };
    }
    case 1:
      return {
        ...flat,
        x: (i - 2.5) * 5,
        y: middle - (i - 2.5) * 5,
        rx: 14,
        ry: -10,
        rz: -3,
        s: 0.96,
      };
    case 2: {
      const moved = ease(span(t, 0.3, 0.7));
      const slot = mix(i, NEW_ORDER[i]!, moved);
      const angle = (slot - 2.5) * (tall ? 11 : 10.5);
      const radius = (tall ? 1.05 : 0.7) * h;
      const lift = i === 3 ? Math.sin(moved * Math.PI) : 0;
      return {
        x: Math.sin((angle * Math.PI) / 180) * radius * (tall ? 0.42 : 1),
        y:
          middle +
          (1 - Math.cos((angle * Math.PI) / 180)) * radius * 0.9 -
          (tall ? 0.03 : 0.02) * h -
          lift * 0.3 * h,
        z: slot * 9 + lift * 120,
        rx: 0,
        ry: 0,
        rz: angle * (tall ? 0.7 : 1) * (1 - lift),
        s: (tall ? 0.6 : 0.62) * (1 + lift * 0.15),
      };
    }
    case 3: {
      const turn =
        i === 2 || i === 4
          ? 90 * (1 - spring(span(t, i === 2 ? 0.28 : 0.42, i === 2 ? 0.6 : 0.74)))
          : 0;
      return tall
        ? { ...cell(2, 0.44 * w, 0.185 * h), ...flat, rz: turn, s: 0.48 }
        : {
            ...cell(6, 0.152 * w, 0),
            ...flat,
            rz: turn,
            s: Math.min(0.62, (0.128 * w) / sheetWidth({ w, h, tall })),
          };
    }
    case 4: {
      const hit = span(t, 0.34, 0.5);
      const jolt = hit > 0 && hit < 1 ? Math.sin(hit * Math.PI * 3) * (1 - hit) : 0;
      const order = [1, 2, 3, 0, 4, 5][i]!; // The page with the table goes on top.
      return {
        x: order * 9 * (order % 2 ? 1 : -1),
        y: middle + jolt * 16,
        z: (5 - order) * 9 - jolt * 40,
        rx: 6 + jolt * 8,
        ry: 0,
        rz: order === 0 ? -2 + jolt * 2 : (order % 2 ? 1 : -1) * (order * 3.4 + jolt * 5),
        s: 1.04,
      };
    }
    case 5:
      return tall
        ? { ...cell(2, 0.44 * w, 0.185 * h), ...flat, s: 0.48 }
        : {
            ...cell(6, 0.152 * w, 0),
            ...flat,
            rz: (i % 2 ? 1 : -1) * 2,
            s: Math.min(0.62, (0.128 * w) / sheetWidth({ w, h, tall })),
          };
    default: {
      const apart = spring(span(t, 0.22, 0.6));
      const side = i < 3 ? -1 : 1;
      const depth = i % 3;
      return {
        x: side * mix(0, tall ? 0.23 * w : 0.15 * w, apart) + depth * 5,
        y: middle - depth * 5,
        z: (5 - i) * 7,
        rx: 8,
        ry: side * apart * -16,
        rz: side * apart * 7,
        s: tall ? 0.72 : 0.82,
      };
    }
  }
}

const sheetWidth = ({ w, h, tall }: Stage) =>
  tall ? Math.min(0.56 * w, 0.34 * h) : Math.min(0.41 * h, 0.3 * w);

/** Each word does what it says. `enter` brings it in, `t` plays while it is on screen. */
function letter(step: number, index: number, count: number, enter: number, t: number) {
  const from = index - (count - 1) / 2;
  const inView = out(clamp(enter * 1.5 - index * 0.06));
  switch (step) {
    case 1: // Letters rush together.
      return `translate(${from * (1 - ease(enter)) * 0.9}em, 0)`;
    case 2: {
      // Comes in misspelled, then fixes itself along with the pages.
      const swap = 1 - ease(span(t, 0.3, 0.7));
      const hop = -Math.sin(swap * Math.PI) * 0.28;
      if (index === 1) return `translate(${mix(0, 0.53, swap)}em, ${(1 - inView) * 1.1 + hop}em)`;
      if (index === 2)
        return `translate(${mix(0, -0.5, swap)}em, ${(1 - inView) * 1.1 - hop * 0.4}em)`;
      return `translate(0, ${(1 - inView) * 1.1}em)`;
    }
    case 3: // Every letter turns upright, one after another.
      return `rotate(${(1 - spring(clamp(enter * 1.7 - index * 0.12))) * -90}deg)`;
    case 4: {
      // Lands with a thump.
      const land = out(span(enter, 0.35, 1));
      const hit = span(t, 0.34, 0.5);
      return `translate(0, ${hit > 0 && hit < 1 ? Math.sin(hit * Math.PI * 4 + index) * (1 - hit) * 0.09 : 0}em) scale(${mix(2.4, 1, land)})`;
    }
    case 5: // Counted in one at a time.
      return `translate(0, ${(1 - spring(clamp(enter * 2 - index * 0.17))) * 1.1}em)`;
    default: {
      const apart = spring(span(t, 0.22, 0.6));
      return `translate(${(index < 2 ? -1 : 1) * apart * 0.2}em, ${(1 - inView) * 1.1}em) rotate(${(index < 2 ? -1 : 1) * apart * 5}deg)`;
    }
  }
}

export function PaperStory({ children }: { children: ReactNode }) {
  const root = useRef<HTMLElement>(null);
  const [live, setLive] = useState(false);
  const drag = useRef(
    PAGES.map(() => ({
      x: 0,
      y: 0,
      vx: 0,
      vy: 0,
      spin: 0,
      vs: 0,
      held: false,
      moved: 0,
      px: 0,
      py: 0,
    })),
  );

  useEffect(() => {
    const still = window.matchMedia('(prefers-reduced-motion: reduce)');
    const update = () => setLive(!still.matches);
    update();
    still.addEventListener('change', update);
    return () => still.removeEventListener('change', update);
  }, []);

  useEffect(() => {
    const section = root.current;
    if (!live || !section) return;
    const all = <T extends Element>(selector: string) => [
      ...section.querySelectorAll<T & HTMLElement>(selector),
    ];
    const sheets = all('.sheet');
    const steps = all('.story-step');
    const verbs = all('.verb');
    const washes = all('.story-wash');
    const letters = steps.map((step) => [...step.querySelectorAll<HTMLElement>('.verb i')]);
    const stamps = all('.sheet-stamp');
    const numbers = all('.sheet-number');
    const copy = section.querySelector<HTMLElement>('.story-copy')!;
    const look = { x: 0, y: 0, tx: 0, ty: 0 };
    const opened = performance.now();
    let stage: Stage = { w: 1, h: 1, tall: false };
    let progress = 0;
    let frame = 0;
    let tone = '';

    const measure = () => {
      const box = section.querySelector('.story-stage')!.getBoundingClientRect();
      stage = { w: box.width, h: box.height, tall: box.width / box.height < 0.95 };
      section.style.setProperty('--sheet', `${sheetWidth(stage)}px`);
      steps.forEach((step, index) => {
        const { verb } = STEPS[index]!;
        const size = Math.min(
          (0.94 * stage.w) / (verb.length * 0.57),
          stage.tall ? 0.3 * stage.h : 0.46 * stage.h,
        );
        step.style.setProperty('--verb', `${size}px`);
      });
    };

    const draw = (now: number) => {
      frame = requestAnimationFrame(draw);
      const box = section.getBoundingClientRect();
      const target = clamp(-box.top / (stage.h * SCREENS_PER_STEP), 0, STEPS.length + 0.6);
      progress += (target - progress) * 0.16;
      if (Math.abs(target - progress) < 0.0004) progress = target;

      const current = STEPS[clamp(Math.floor(progress + 0.28) - 1, 0, STEPS.length - 1)]!;
      const nextTone =
        box.bottom < 64 ? '' : progress < 0.72 ? 'page' : 'dark' in current ? 'dark' : 'light';
      if (nextTone !== tone) {
        tone = nextTone;
        if (tone) document.documentElement.dataset.story = tone;
        else delete document.documentElement.dataset.story;
      }
      if (box.bottom < 0) return;

      look.x += (look.tx - look.x) * 0.06;
      look.y += (look.ty - look.y) * 0.06;

      // Each step arrives during the last 60% of the scroll before it, then plays.
      const step = Math.floor(progress);
      const travel = span(progress - step, 0.45, 1);
      const enter = (index: number) => span(progress, index - 0.55, index);
      const play = (index: number) => span(progress, index - 0.12, index + 0.5);

      copy.style.transform = `translateY(${-ease(span(progress, 0, 0.7)) * 60}vh)`;
      copy.style.visibility = progress > 0.75 ? 'hidden' : '';

      washes.forEach((wash, index) => {
        const open = ease(enter(index + 1));
        wash.style.clipPath = `circle(${open * 125}% at 50% 68%)`;
        wash.style.visibility = open === 0 || progress > index + 2.02 ? 'hidden' : '';
      });

      steps.forEach((element, index) => {
        const into = enter(index + 1);
        const leave = index === STEPS.length - 1 ? 0 : span(progress, index + 1.4, index + 1.6);
        const shown = into > 0 && leave < 1;
        element.classList.toggle('is-shown', into > 0.75 && leave < 0.4);
        // Captions stay focusable, so the keyboard can reach every step.
        verbs[index]!.style.visibility = shown ? '' : 'hidden';
        if (!shown) return;
        element.style.setProperty('--leave', String(ease(leave)));
        letters[index]!.forEach((glyph, at, { length }) => {
          glyph.style.transform = letter(index + 1, at, length, into, play(index + 1));
        });
        element.style.setProperty(
          '--ink',
          String(index === 0 || index === 2 || index === 3 ? span(into, 0.2, 0.6) : 1),
        );
      });

      sheets.forEach((sheet, index) => {
        const late = ease(clamp(travel * 1.35 - index * 0.07));
        const a = pose(Math.min(step, 6), index, play(step), stage);
        const b = pose(Math.min(step + 1, 6), index, play(step + 1), stage);
        const at = {} as Pose;
        for (const key of Object.keys(a) as (keyof Pose)[]) at[key] = mix(a[key], b[key], late);

        // Loose pages drift, follow the cursor and can be thrown.
        const loose = 1 - clamp(progress * 1.6);
        const held = drag.current[index]!;
        if (!held.held) {
          held.x += held.vx;
          held.y += held.vy;
          held.vx *= 0.94;
          held.vy *= 0.94;
          const edgeX = stage.w / 2 - 60;
          const edgeY = stage.h / 2 - 60;
          if (Math.abs(at.x + held.x) > edgeX)
            held.vx = -Math.sign(at.x + held.x) * Math.max(2, Math.abs(held.vx) * 0.6);
          if (Math.abs(at.y + held.y) > edgeY)
            held.vy = -Math.sign(at.y + held.y) * Math.max(2, Math.abs(held.vy) * 0.6);
        }
        held.spin += held.vs;
        held.vs *= 0.95;
        const rest = Math.round(held.spin / 360) * 360;
        if (Math.abs(held.vs) < 1.2) held.spin += (rest - held.spin) * 0.08;
        if (loose === 0) held.x = held.y = held.vx = held.vy = held.spin = held.vs = 0;

        const drop = out(clamp((now - opened - index * 90) / 1000));
        const drift = Math.sin(now / 1400 + index * 1.7) * 8 * loose;
        const depth = 0.4 + index * 0.18;
        const arc = Math.sin(late * Math.PI) * 90;
        // Stacked by z-index, so tilted pages never slice through each other.
        sheet.style.zIndex = String(Math.round(at.z + (held.held ? 500 : 0)));
        sheet.style.transform =
          `translate(-50%, -50%) perspective(1500px) translate3d(${at.x + held.x * loose + look.x * 26 * depth * loose}px, ` +
          `${at.y + held.y * loose + drift + look.y * 16 * depth * loose - (1 - drop) * stage.h * 1.1}px, ${at.z + arc + (held.held ? 140 : 0)}px) ` +
          `rotateX(${at.rx + (1 - drop) * 70 - look.y * 8 * loose}deg) ` +
          `rotateY(${at.ry + held.spin * loose + look.x * 12 * loose + Math.sin(late * Math.PI) * (index % 2 ? 26 : -26)}deg) ` +
          `rotateZ(${at.rz + (1 - drop) * (index % 2 ? 60 : -60) + held.vx * 0.5 * loose}deg) scale(${at.s})`;
      });

      const stamp = span(play(4), 0.24, 0.38);
      const gone = span(progress, 4.5, 4.8);
      stamps.forEach((element) => {
        element.style.opacity = String((stamp > 0 ? mix(0.2, 0.85, stamp) : 0) * (1 - gone));
        element.style.transform = `rotate(-38deg) scale(${mix(3.4, 1, stamp ** 3)})`;
      });
      numbers.forEach((element, index) => {
        const pop = spring(clamp(play(5) * 2.2 - index * 0.2));
        const settle = 1 - span(progress, 5.5, 5.8);
        element.style.transform = `scale(${pop * settle})`;
      });
    };

    const point = (event: globalThis.PointerEvent) => {
      if (event.pointerType !== 'mouse') return;
      look.tx = event.clientX / window.innerWidth - 0.5;
      look.ty = event.clientY / window.innerHeight - 0.5;
    };

    const resize = new ResizeObserver(measure);
    resize.observe(section.querySelector('.story-stage')!);
    measure();
    window.addEventListener('pointermove', point, { passive: true });
    frame = requestAnimationFrame(draw);
    return () => {
      cancelAnimationFrame(frame);
      resize.disconnect();
      window.removeEventListener('pointermove', point);
      delete document.documentElement.dataset.story;
    };
  }, [live]);

  const hold = (index: number) => ({
    onPointerDown: (event: PointerEvent<HTMLDivElement>) => {
      if (!live) return;
      event.currentTarget.setPointerCapture(event.pointerId);
      Object.assign(drag.current[index]!, {
        held: true,
        moved: 0,
        vx: 0,
        vy: 0,
        px: event.clientX,
        py: event.clientY,
      });
    },
    onPointerMove: (event: PointerEvent<HTMLDivElement>) => {
      const page = drag.current[index]!;
      if (!page.held) return;
      page.vx = event.clientX - page.px;
      page.vy = event.clientY - page.py;
      page.x += page.vx;
      page.y += page.vy;
      page.moved += Math.abs(page.vx) + Math.abs(page.vy);
      page.px = event.clientX;
      page.py = event.clientY;
    },
    onPointerUp: () => {
      const page = drag.current[index]!;
      page.held = false;
      if (page.moved < 6) page.vs = 18; // A tap flips the page over and back.
    },
    onPointerCancel: () => {
      drag.current[index]!.held = false;
    },
  });

  /** Tabbing to a step's link scrolls to that step. */
  const reveal = (index: number) => {
    const section = root.current;
    if (
      !live ||
      !section ||
      section.querySelectorAll('.story-step')[index]!.classList.contains('is-shown')
    )
      return;
    const top = section.getBoundingClientRect().top + window.scrollY;
    window.scrollTo({ top: top + (index + 1.2) * window.innerHeight * SCREENS_PER_STEP });
  };

  return (
    <section
      ref={root}
      className={live ? 'story is-live' : 'story'}
      style={{ '--screens': (STEPS.length + 0.6) * SCREENS_PER_STEP + 1 } as CSSProperties}
    >
      <div className="story-stage">
        {STEPS.map((step) => (
          <div key={step.id} className="story-wash" style={{ background: step.color }} />
        ))}
        <div className="story-copy">{children}</div>
        <div className="story-pages" aria-hidden>
          {PAGES.map((page) => (
            <div key={page} className="sheet" {...hold(page)}>
              <div className="sheet-face">
                <ReportPage index={page} />
                {page === 3 ? <b className="sheet-stamp">DRAFT</b> : null}
                <b className="sheet-number">{page + 1}</b>
              </div>
              <div className="sheet-back" />
            </div>
          ))}
        </div>
        <ol className="story-steps">
          {STEPS.map((step, index) => (
            <li
              key={step.id}
              className={'dark' in step ? 'story-step on-dark' : 'story-step'}
              style={{ '--step': step.color } as CSSProperties}
            >
              <h2 className="verb">
                <span className="sr-only">{step.verb}</span>
                <span aria-hidden>
                  {[...step.verb].map((glyph, at) => (
                    <i key={at}>{glyph}</i>
                  ))}
                </span>
              </h2>
              <div className="story-caption">
                <p>{step.text}</p>
                <a href={consoleToolUrl(step.id)} onFocus={() => reveal(index)}>
                  POST /api/v1/{step.endpoint}
                </a>
              </div>
            </li>
          ))}
        </ol>
      </div>
    </section>
  );
}
