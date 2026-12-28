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
import { reorderPages } from '../../../workers/pdf-core-worker.client.js';
import { ReorderOptionsSchema } from '@pdf-everything/types';
import type { Response } from 'express';
import { FilesService } from '../../../files/files.service.js';
import { transformPdf } from '../../../common/transform-pdf.js';

@ApiTags('organize')
@Controller('v1/organize')
export class ReorderController {
  constructor(private readonly files: FilesService) {}

  @Post('reorder')
  @HttpCode(200)
  @UseInterceptors(FileInterceptor('file'))
  @ApiOperation({ summary: 'Reorder pages — order must be a permutation of 1..N' })
  @ApiConsumes('multipart/form-data', 'application/json')
  @ApiBody({
    schema: {
      type: 'object',
      properties: {
        file: { type: 'string', format: 'binary' },
        options: { type: 'string', description: 'JSON: { order: [3,1,2,4] }' },
      },
    },
  })
  async reorder(
    @UploadedFile() upload: Express.Multer.File | undefined,
    @Body() body: { fileIds?: string[]; options?: unknown },
    @Query('output') output: 'binary' | 'ref' = 'binary',
    @Res() res: Response,
  ) {
    return transformPdf(
      { upload, body, output, res, files: this.files },
      ReorderOptionsSchema,
      reorderPages,
      'reordered',
    );
  }
}
