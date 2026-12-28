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
import { watermarkPdf } from '../../../workers/pdf-core-worker.client.js';
import { WatermarkOptionsSchema } from '@pdf-everything/types';
import type { Response } from 'express';
import { FilesService } from '../../../files/files.service.js';
import { transformPdf } from '../../../common/transform-pdf.js';

@ApiTags('edit')
@Controller('v1/edit')
export class WatermarkController {
  constructor(private readonly files: FilesService) {}

  @Post('watermark')
  @HttpCode(200)
  @UseInterceptors(FileInterceptor('file'))
  @ApiOperation({ summary: 'Add a text watermark to PDF pages' })
  @ApiConsumes('multipart/form-data', 'application/json')
  @ApiBody({
    schema: {
      type: 'object',
      properties: {
        file: { type: 'string', format: 'binary' },
        options: {
          type: 'string',
          description:
            'JSON WatermarkOptions: { text, position, fontSize, opacity, rotation, pages? }',
        },
      },
    },
  })
  async run(
    @UploadedFile() upload: Express.Multer.File | undefined,
    @Body() body: { fileIds?: string[]; options?: unknown },
    @Query('output') output: 'binary' | 'ref' = 'binary',
    @Res() res: Response,
  ) {
    return transformPdf(
      { upload, body, output, res, files: this.files },
      WatermarkOptionsSchema,
      watermarkPdf,
      'watermarked',
    );
  }
}
