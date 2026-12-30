import {
  Body,
  Controller,
  HttpCode,
  Post,
  Query,
  Res,
  UploadedFile,
  UseInterceptors,
} from '@nestjs/common';
import { FileInterceptor } from '@nestjs/platform-express';
import { ApiBody, ApiConsumes, ApiOperation, ApiTags } from '@nestjs/swagger';
import { extractPages } from '../../../workers/pdf-core-worker.client.js';
import { ExtractPagesOptionsSchema } from '@pdf-everything/types';
import type { Response } from 'express';
import { FilesService } from '../../../files/files.service.js';
import { transformPdf } from '../../../common/transform-pdf.js';

@ApiTags('organize')
@Controller('v1/organize')
export class ExtractPagesController {
  constructor(private readonly files: FilesService) {}

  @Post('extract-pages')
  @HttpCode(200)
  @UseInterceptors(FileInterceptor('file'))
  @ApiOperation({
    summary: 'Extract specified pages into a new PDF',
    description:
      'This is not redaction: a drawing or font that a removed page shares with a kept page stays in the file as a whole. Do not use it to protect information in such drawings.',
  })
  @ApiConsumes('multipart/form-data', 'application/json')
  @ApiBody({
    schema: {
      type: 'object',
      properties: {
        file: { type: 'string', format: 'binary' },
        options: { type: 'string', description: 'JSON: { pages: "1-3,5,8-10" }' },
      },
    },
  })
  async extract(
    @UploadedFile() upload: Express.Multer.File | undefined,
    @Body() body: { fileIds?: string[]; options?: unknown },
    @Query('output') output: 'binary' | 'ref' = 'binary',
    @Res() res: Response,
  ) {
    return transformPdf(
      { upload, body, output, res, files: this.files },
      ExtractPagesOptionsSchema,
      extractPages,
      'extracted',
    );
  }
}
