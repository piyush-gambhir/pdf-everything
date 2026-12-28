import type { Response } from 'express';
import type { ZodType } from 'zod';
import type { FilesService } from '../files/files.service.js';
import { outputName } from '../modules/organize/shared.js';
import { loadInputs } from './load-inputs.js';
import { parseOptions } from './parse-options.js';
import { respondWithPdf } from './respond.js';

export async function transformPdf<T>(
  {
    upload,
    body,
    output,
    res,
    files,
  }: {
    upload?: Express.Multer.File;
    body: { fileIds?: string[]; options?: unknown };
    output: 'binary' | 'ref';
    res: Response;
    files: FilesService;
  },
  schema: ZodType<T>,
  transform: (file: Buffer, options: T) => Promise<Buffer>,
  suffix: string,
) {
  const { buffers, originalNames } = await loadInputs({
    uploads: upload ? [upload] : undefined,
    fileIds: body?.fileIds,
    files,
  });
  await respondWithPdf({
    res,
    buffer: await transform(buffers[0]!, parseOptions(body.options, schema)),
    filename: outputName(originalNames[0], suffix),
    outputMode: output,
    files,
  });
}
