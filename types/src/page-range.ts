import { z } from 'zod';

function bounds(part: string): [number, number] {
  const [first, last = first] = part.trim().split('-');
  return [Number(first), Number(last)];
}

export const PageRangeStringSchema = z
  .string()
  .min(1)
  .regex(/^(\d+(-\d+)?)(,\s*\d+(-\d+)?)*$/, 'Use "1-3,5,7-9" format')
  .refine(
    (input) =>
      input.split(',').every((part) => {
        const [start, end] = bounds(part);
        return (
          Number.isSafeInteger(start) && Number.isSafeInteger(end) && start >= 1 && end >= start
        );
      }),
    'Page numbers must be positive and ranges cannot run backwards',
  );

export type PageRangeString = z.infer<typeof PageRangeStringSchema>;

export function parsePageRange(
  input: string,
  totalPages: number,
  order: 'document' | 'input' = 'document',
): number[] {
  const pages = new Set<number>();
  for (const part of PageRangeStringSchema.parse(input).split(',')) {
    const [start, end] = bounds(part);
    for (let i = start; i <= Math.min(end, totalPages); i++) pages.add(i);
  }
  return order === 'input' ? [...pages] : [...pages].sort((a, b) => a - b);
}
