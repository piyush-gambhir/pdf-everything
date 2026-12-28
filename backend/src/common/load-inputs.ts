import { BadRequestException } from '@nestjs/common';
import type { FilesService } from '../files/files.service.js';

export async function loadInputs(args: {
  uploads?: Array<{ buffer: Buffer; originalname: string; mimetype: string }>;
  fileIds?: unknown;
  maxFiles?: number;
  files: FilesService;
}): Promise<{ buffers: Buffer[]; originalNames: string[] }> {
  const max = args.maxFiles ?? 1;
  const uploads = args.uploads ?? [];
  if (!Array.isArray(uploads)) throw new BadRequestException('Expected an array of uploads');
  if (uploads.length > 0) {
    if (uploads.length > max) throw new BadRequestException(`Expected at most ${max} files`);
    return {
      buffers: uploads.map((u) => u.buffer),
      originalNames: uploads.map((u) => u.originalname),
    };
  }

  if (!Array.isArray(args.fileIds) || args.fileIds.length === 0) {
    throw new BadRequestException(
      'Provide files via multipart/form-data OR JSON body with { fileIds: [...] }',
    );
  }

  if (
    args.fileIds.length > max ||
    args.fileIds.some((id) => typeof id !== 'string' || !id.trim())
  ) {
    throw new BadRequestException(`Expected at most ${max} non-empty string file IDs`);
  }
  const buffers: Buffer[] = [];
  const originalNames: string[] = [];
  for (const id of args.fileIds) {
    const { meta, buffer } = await args.files.getRequired(id);
    buffers.push(buffer);
    originalNames.push(meta.originalName);
  }
  return { buffers, originalNames };
}
