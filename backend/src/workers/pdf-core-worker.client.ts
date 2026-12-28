import type {
  CropOptions,
  ExtractPagesOptions,
  ExtractTextOptions,
  FormFieldInfo,
  FormsFillOptions,
  ImagesToPdfOptions,
  MetadataOptions,
  PageNumberOptions,
  PageSizeConvertOptions,
  RemovePagesOptions,
  ReorderOptions,
  ResizePagesOptions,
  RotateOptions,
  SplitOptions,
  WatermarkOptions,
} from '@pdf-everything/types';
import { ClientGoneError, workerSignal } from '../common/client-signal.js';
import { timerMs } from '../common/env.js';

type WorkerResult =
  | { kind: 'pdf'; data: string; meta?: Record<string, unknown> }
  | { kind: 'pdfs'; data: string[] }
  | { kind: 'text'; text: string; meta?: Record<string, unknown> }
  | { kind: 'json'; value: unknown };

export class PdfCoreWorkerError extends Error {
  constructor(
    public readonly code: string,
    public readonly status: number,
    message: string,
  ) {
    super(message);
    this.name = 'PdfCoreWorkerError';
  }
}

const workerOrigin = (process.env.PDF_CORE_WORKER_URL ?? 'http://127.0.0.1:8020').replace(
  /\/+$/,
  '',
);
const workerToken = process.env.PDF_CORE_WORKER_TOKEN?.trim();
const workerTimeoutMs = timerMs(process.env.PDF_CORE_WORKER_TIMEOUT_MS) ?? 120_000;

async function execute(
  operation: string,
  files: Array<Buffer | Uint8Array>,
  options: unknown = {},
): Promise<WorkerResult> {
  const signal = workerSignal(workerTimeoutMs);
  const stopped = () =>
    signal.reason instanceof ClientGoneError
      ? signal.reason
      : new PdfCoreWorkerError(
          'worker_timeout',
          504,
          `The PDF core worker did not answer within ${workerTimeoutMs} ms.`,
        );
  let response: Response;
  try {
    response = await fetch(`${workerOrigin}/v1/execute/${operation}`, {
      method: 'POST',
      headers: {
        'content-type': 'application/json',
        ...(workerToken ? { authorization: `Bearer ${workerToken}` } : {}),
      },
      body: JSON.stringify({
        files: files.map((file) => Buffer.from(file).toString('base64')),
        options,
      }),
      signal,
    });
  } catch (error) {
    if (signal.aborted) throw stopped();
    throw new PdfCoreWorkerError(
      'worker_unavailable',
      503,
      error instanceof Error ? error.message : 'PDF core worker is unavailable.',
    );
  }

  const body = (await response.json().catch(() => null)) as
    WorkerResult | { error?: string; message?: string } | null;
  if (signal.aborted) throw stopped();
  if (!response.ok) {
    const problem = body && 'error' in body ? body : null;
    throw new PdfCoreWorkerError(
      problem?.error ?? 'worker_failed',
      response.status,
      problem?.message ?? `PDF core worker returned HTTP ${response.status}.`,
    );
  }
  if (!body || !('kind' in body)) {
    throw new PdfCoreWorkerError(
      'invalid_worker_response',
      502,
      'Invalid PDF core worker response.',
    );
  }
  return body;
}

async function expectPdf(
  operation: string,
  files: Array<Buffer | Uint8Array>,
  options?: unknown,
): Promise<{ pdf: Buffer; meta: Record<string, unknown> }> {
  const result = await execute(operation, files, options);
  if (result.kind !== 'pdf') {
    throw new PdfCoreWorkerError('invalid_worker_response', 502, `Expected PDF from ${operation}.`);
  }
  return { pdf: Buffer.from(result.data, 'base64'), meta: result.meta ?? {} };
}

export async function mergePdfs(inputs: Array<Buffer | Uint8Array>): Promise<Buffer> {
  return (await expectPdf('merge', inputs)).pdf;
}

export async function splitPdf(
  input: Buffer | Uint8Array,
  options: SplitOptions,
): Promise<Buffer[]> {
  const result = await execute('split', [input], options);
  if (result.kind !== 'pdfs') {
    throw new PdfCoreWorkerError('invalid_worker_response', 502, 'Expected PDFs from split.');
  }
  return result.data.map((part) => Buffer.from(part, 'base64'));
}

function singlePdf<T>(operation: string) {
  return async (input: Buffer | Uint8Array, options: T) =>
    (await expectPdf(operation, [input], options)).pdf;
}

export const rotatePdf = singlePdf<RotateOptions>('rotate');

export const removePages = singlePdf<RemovePagesOptions>('remove-pages');

export const extractPages = singlePdf<ExtractPagesOptions>('extract-pages');

export const reorderPages = singlePdf<ReorderOptions>('reorder');

export const cropPdf = singlePdf<CropOptions>('crop');

export const watermarkPdf = singlePdf<WatermarkOptions>('watermark');

export const addPageNumbers = singlePdf<PageNumberOptions>('page-numbers');

export const editMetadata = singlePdf<MetadataOptions>('metadata');

export async function imagesToPdf(
  inputs: Array<Buffer | Uint8Array>,
  options: ImagesToPdfOptions,
): Promise<Buffer> {
  return (await expectPdf('images-to-pdf', inputs, options)).pdf;
}

export async function extractText(
  input: Buffer | Uint8Array,
  options: ExtractTextOptions,
): Promise<{ text: string; pageCount: number }> {
  const result = await execute('extract-text', [input], options);
  if (result.kind !== 'text') {
    throw new PdfCoreWorkerError('invalid_worker_response', 502, 'Expected text response.');
  }
  return { text: result.text, pageCount: Number(result.meta?.pageCount ?? 0) };
}

export const resizePages = singlePdf<ResizePagesOptions>('resize-pages');

export const convertPageSize = singlePdf<PageSizeConvertOptions>('page-size-convert');

export async function fillForm(
  input: Buffer | Uint8Array,
  options: FormsFillOptions,
): Promise<{ pdf: Buffer; filled: string[]; missing: string[] }> {
  const result = await expectPdf('forms-fill', [input], options);
  return {
    pdf: result.pdf,
    filled: Array.isArray(result.meta.filled) ? result.meta.filled.map(String) : [],
    missing: Array.isArray(result.meta.missing) ? result.meta.missing.map(String) : [],
  };
}

export async function flattenForm(input: Buffer | Uint8Array): Promise<Buffer> {
  return (await expectPdf('forms-flatten', [input])).pdf;
}

export async function extractFormData(input: Buffer | Uint8Array): Promise<FormFieldInfo[]> {
  const result = await execute('forms-extract', [input]);
  if (result.kind !== 'json' || !Array.isArray(result.value)) {
    throw new PdfCoreWorkerError('invalid_worker_response', 502, 'Expected form field data.');
  }
  return result.value as FormFieldInfo[];
}
