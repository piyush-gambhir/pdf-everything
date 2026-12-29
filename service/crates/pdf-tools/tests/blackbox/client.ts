/** The functions of pdf-core-worker, each a request to the server under test. */

/** A server without a token, and one that wants `test-token`. */
export const origin = process.env.PDF_TOOLS_URL ?? 'http://127.0.0.1:8020';
const guarded = process.env.PDF_TOOLS_GUARDED_URL ?? 'http://127.0.0.1:8021';

type Bytes = Buffer | Uint8Array;

export class PdfCoreError extends Error {
  constructor(
    message: string,
    readonly code: string,
    readonly status: number,
  ) {
    super(message);
  }
}
export class InvalidPdfError extends PdfCoreError {}
export class PageOutOfRangeError extends PdfCoreError {}
export class EmptyInputError extends PdfCoreError {}

const errors: Record<string, typeof PdfCoreError> = {
  INVALID_PDF: InvalidPdfError,
  PAGE_OUT_OF_RANGE: PageOutOfRangeError,
  EMPTY_INPUT: EmptyInputError,
};

export function post(operation: string, files: Bytes[], options: unknown, signal?: AbortSignal) {
  return fetch(`${origin}/v1/execute/${operation}`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({
      files: files.map((file) => Buffer.from(file).toString('base64')),
      options,
    }),
    signal,
  });
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export async function execute(operation: string, files: Bytes[], options: unknown): Promise<any> {
  const response = await post(operation, files, options);
  const body = await response.json();
  if (response.ok) return body;
  throw new (errors[body.error] ?? PdfCoreError)(body.message, body.error, response.status);
}

const pdf =
  (operation: string) =>
  async (input: Bytes, options: unknown = {}) =>
    Buffer.from((await execute(operation, [input], options)).data, 'base64');

export const rotatePdf = pdf('rotate');
export const removePages = pdf('remove-pages');
export const extractPages = pdf('extract-pages');
export const reorderPages = pdf('reorder');
export const cropPdf = pdf('crop');
export const watermarkPdf = pdf('watermark');
export const addPageNumbers = pdf('page-numbers');
export const editMetadata = pdf('metadata');
export const resizePages = pdf('resize-pages');
export const convertPageSize = pdf('page-size-convert');
export const flattenForm = pdf('forms-flatten');

export const mergePdfs = async (inputs: Bytes[]) =>
  Buffer.from((await execute('merge', inputs, {})).data, 'base64');

export const splitPdf = async (input: Bytes, options: unknown) =>
  (await execute('split', [input], options)).data.map((part: string) =>
    Buffer.from(part, 'base64'),
  ) as Buffer[];

export const imagesToPdf = async (inputs: Bytes[], options: unknown = {}) =>
  Buffer.from((await execute('images-to-pdf', inputs, options)).data, 'base64');

export async function extractText(input: Bytes, options: unknown = {}) {
  const { text, meta } = await execute('extract-text', [input], options);
  return { text, pageCount: meta.pageCount } as { text: string; pageCount: number };
}

export async function fillForm(input: Bytes, options: unknown) {
  const { data, meta } = await execute('forms-fill', [input], options);
  return { pdf: Buffer.from(data, 'base64'), ...meta } as {
    pdf: Buffer;
    filled: string[];
    missing: string[];
  };
}

export const extractFormData = async (input: Bytes) =>
  (await execute('forms-extract', [input], {})).value as Array<{
    name: string;
    type: string;
    value: unknown;
    options?: string[];
  }>;

/** Stands for the server that http.test.ts would start: one that runs already. */
export async function createCoreWorkerServer({ apiToken }: { apiToken: string | null }) {
  const { port, hostname } = new URL(apiToken ? guarded : origin);
  if (hostname !== '127.0.0.1') throw new Error('The servers under test must be on 127.0.0.1.');
  return {
    address: () => ({ port: Number(port) }),
    close: (done: () => void) => done(),
  };
}
