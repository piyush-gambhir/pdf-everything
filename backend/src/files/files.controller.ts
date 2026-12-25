import { pipeline } from 'node:stream/promises';
import {
  BadRequestException,
  Controller,
  Delete,
  Get,
  HttpCode,
  HttpException,
  HttpStatus,
  Logger,
  Param,
  Post,
  Req,
  Res,
  UploadedFile,
  UseInterceptors,
} from '@nestjs/common';
import { FileInterceptor } from '@nestjs/platform-express';
import { ApiBody, ApiConsumes, ApiOperation, ApiTags } from '@nestjs/swagger';
import type { Request, Response } from 'express';
import { FilesService } from './files.service.js';
import type { ByteRange } from './storage/storage.service.js';

@ApiTags('files')
@Controller('v1/files')
export class FilesController {
  private readonly logger = new Logger(FilesController.name);

  constructor(private readonly files: FilesService) {}

  @Post()
  @HttpCode(201)
  @UseInterceptors(FileInterceptor('file'))
  @ApiOperation({ summary: 'Upload a file and get a fileId for later use' })
  @ApiConsumes('multipart/form-data')
  @ApiBody({
    schema: {
      type: 'object',
      properties: { file: { type: 'string', format: 'binary' } },
      required: ['file'],
    },
  })
  async upload(@UploadedFile() file?: Express.Multer.File) {
    if (!file) throw new BadRequestException('file is required (multipart field "file")');
    return this.files.upload(file);
  }

  @Get(':id')
  @ApiOperation({ summary: 'Get file metadata' })
  async meta(@Param('id') id: string) {
    return this.files.meta(id);
  }

  @Get(':id/content')
  @ApiOperation({ summary: 'Download file content' })
  async download(@Param('id') id: string, @Req() req: Request, @Res() res: Response) {
    const meta = await this.files.contentMeta(id);
    const etag = `"${meta.sha256}"`;
    const disposition = `attachment; filename="${encodeURIComponent(meta.originalName)}"`;

    res.setHeader('ETag', etag);
    if (req.fresh) {
      res.status(304).setHeader('Content-Disposition', disposition).end();
      return;
    }
    // Set again below: an error response must not carry the file's validator.
    res.removeHeader('ETag');

    const range = requestedRange(req, meta.size, etag);
    if (range === 'unsatisfiable') {
      res.setHeader('Content-Range', `bytes */${meta.size}`);
      throw new HttpException(
        'The requested range is outside the file',
        HttpStatus.REQUESTED_RANGE_NOT_SATISFIABLE,
      );
    }

    const content = await this.files.read(id, range);
    try {
      res
        .status(range ? 206 : 200)
        .setHeader('Content-Type', meta.mime)
        .setHeader('Content-Length', range ? range.end - range.start + 1 : meta.size)
        .setHeader('Content-Disposition', disposition)
        .setHeader('ETag', etag)
        .setHeader('Accept-Ranges', 'bytes');
      if (range) res.setHeader('Content-Range', `bytes ${range.start}-${range.end}/${meta.size}`);
      if (req.method === 'HEAD') {
        content.destroy();
        res.end();
        return;
      }
      await pipeline(content, res);
    } catch (error) {
      content.destroy();
      // Nobody is left to answer once the connection is closed. Only a failed read is worth a log.
      if (!res.destroyed) throw error;
      if (!isDisconnect(error)) this.logger.error(`Download of file ${id} failed`, error);
    }
  }

  @Delete(':id')
  @HttpCode(204)
  @ApiOperation({ summary: 'Delete a file immediately' })
  async remove(@Param('id') id: string) {
    await this.files.delete(id);
  }
}

/**
 * The single byte range to send, or undefined for the whole file. Several ranges, other units and
 * malformed headers are ignored, as RFC 9110 allows, and so is a range for an outdated copy.
 */
function requestedRange(
  req: Request,
  size: number,
  etag: string,
): ByteRange | 'unsatisfiable' | undefined {
  const match = /^bytes=(\d*)-(\d*)$/.exec(req.headers.range ?? '');
  const ifRange = req.headers['if-range'];
  if (req.method !== 'GET' || !match || (ifRange && ifRange !== etag)) return undefined;
  const [, first, last] = match;
  if (!first && !last) return undefined;
  if (first && last && Number(first) > Number(last)) return undefined;
  const start = first ? Number(first) : Math.max(0, size - Number(last));
  const end = first && last ? Math.min(Number(last), size - 1) : size - 1;
  return start > end ? 'unsatisfiable' : { start, end };
}

function isDisconnect(error: unknown): boolean {
  const code = (error as NodeJS.ErrnoException).code ?? '';
  return ['ERR_STREAM_PREMATURE_CLOSE', 'ERR_STREAM_UNABLE_TO_PIPE'].includes(code);
}
