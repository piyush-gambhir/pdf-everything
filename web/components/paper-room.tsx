'use client';

import { type ReactNode, useEffect, useRef } from 'react';

const COLORS = [
  '#ffffff',
  '#ff7350',
  '#ffffff',
  '#ffc83d',
  '#ffffff',
  '#6f9cff',
  '#ffffff',
  '#4fd68c',
  '#ffffff',
  '#bb9bff',
  '#ffffff',
  '#ffffff',
];

/** Pages float around a closed room. Push them as hard as you like, they stay inside. */
export function PaperRoom({ children }: { children: ReactNode }) {
  const room = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const box = room.current;
    if (!box || window.matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    const elements = [...box.querySelectorAll<HTMLElement>('.floater')];
    const cursor = { x: -999, y: -999 };
    let w = box.clientWidth;
    let h = box.clientHeight;
    const pages = elements.map((element, index) => ({
      element,
      r: element.offsetWidth * 0.6,
      x: ((index * 0.37 + 0.12) % 1) * w,
      y: ((index * 0.61 + 0.2) % 1) * h,
      vx: Math.cos(index * 2.4) * 0.9,
      vy: Math.sin(index * 2.4) * 0.9,
      a: index * 47,
      va: index % 2 ? 0.16 : -0.16,
    }));
    let frame = 0;
    const copy = box.querySelector<HTMLElement>('.room-copy')!;
    // Nobody starts on top of the words.
    for (const page of pages) {
      const inside =
        Math.abs(page.x - w / 2) < copy.offsetWidth / 2 + page.r &&
        Math.abs(page.y - h / 2) < copy.offsetHeight / 2 + page.r;
      if (inside) page.y = page.y < h / 2 ? page.r : h - page.r;
    }

    const draw = () => {
      for (const page of pages) {
        const dx = page.x - cursor.x;
        const dy = page.y - cursor.y;
        const near = Math.hypot(dx, dy) || 1;
        if (near < 190) {
          const push = (1 - near / 190) * 2.6;
          page.vx += (dx / near) * push;
          page.vy += (dy / near) * push;
          page.va += (dx > 0 ? 1 : -1) * push * 0.25;
        }
        // The words are furniture: pages drift around them.
        const gapX = copy.offsetWidth / 2 + page.r - Math.abs(page.x - w / 2);
        const gapY = copy.offsetHeight / 2 + page.r - Math.abs(page.y - h / 2);
        if (gapX > 0 && gapY > 0) {
          if (gapX < gapY && w > copy.offsetWidth + page.r * 4)
            page.vx += page.x < w / 2 ? -0.22 : 0.22;
          else page.vy += page.y < h / 2 ? -0.22 : 0.22;
        }
        const speed = Math.hypot(page.vx, page.vy);
        const drag = speed > 0.9 ? 0.975 : 1;
        page.vx *= drag;
        page.vy *= drag;
        page.va = page.va * 0.985 + Math.sign(page.va || 1) * 0.0025;
        page.x += page.vx;
        page.y += page.vy;
        page.a += page.va;
        const hitX = page.x < page.r || page.x > w - page.r;
        const hitY = page.y < page.r || page.y > h - page.r;
        if (hitX) page.vx = Math.abs(page.vx) * (page.x < page.r ? 1 : -1);
        if (hitY) page.vy = Math.abs(page.vy) * (page.y < page.r ? 1 : -1);
        page.x = Math.min(Math.max(page.x, page.r), w - page.r);
        page.y = Math.min(Math.max(page.y, page.r), h - page.r);
        page.element.style.transform = `translate(${page.x}px, ${page.y}px) translate(-50%, -50%) rotate(${page.a}deg)`;
      }
      frame = requestAnimationFrame(draw);
    };

    const point = (event: PointerEvent) => {
      const at = box.getBoundingClientRect();
      cursor.x = event.clientX - at.left;
      cursor.y = event.clientY - at.top;
    };
    const leave = () => {
      cursor.x = cursor.y = -999;
    };
    const seen = new IntersectionObserver(([entry]) => {
      cancelAnimationFrame(frame);
      if (entry!.isIntersecting) frame = requestAnimationFrame(draw);
    });
    const resize = new ResizeObserver(() => {
      w = box.clientWidth;
      h = box.clientHeight;
    });
    seen.observe(box);
    resize.observe(box);
    box.addEventListener('pointermove', point, { passive: true });
    box.addEventListener('pointerleave', leave);
    return () => {
      cancelAnimationFrame(frame);
      seen.disconnect();
      resize.disconnect();
      box.removeEventListener('pointermove', point);
      box.removeEventListener('pointerleave', leave);
    };
  }, []);

  return (
    <div ref={room} className="room">
      <div aria-hidden className="absolute inset-0">
        {COLORS.map((color, index) => (
          <span
            key={index}
            className="floater"
            style={{
              background: color,
              left: 0,
              top: 0,
              transform: `translate(${((index * 29) % 88) + 4}cqw, ${index % 2 ? 3 + ((index * 5) % 9) : 78 + ((index * 5) % 9)}cqh) rotate(${index * 47}deg)`,
            }}
          />
        ))}
      </div>
      <div className="room-copy">{children}</div>
    </div>
  );
}
