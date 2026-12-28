import { Files } from 'lucide-react';
import { site } from '@/lib/site';

export function Brand() {
  return (
    <span className="inline-flex items-center gap-2.5 whitespace-nowrap text-[1.0625rem] font-semibold tracking-[-0.01em]">
      <span className="grid size-7 shrink-0 place-items-center rounded-md bg-white text-[#14171c]">
        <Files aria-hidden="true" className="size-[1.125rem]" strokeWidth={2} />
      </span>
      {site.name}
    </span>
  );
}
