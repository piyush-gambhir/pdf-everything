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
import { cropPdf } from '../../../workers/pdf-core-worker.client.js';
import { CropOptionsSchema } from '@pdf-everything/types';
import type { Response } from 'express';
import { FilesService } from '../../../files/files.service.js';
import { transformPdf } from '../../../common/transform-pdf.js';

@ApiTags('organize')
@Controller('v1/organize')
export class CropController {
  constructor(private readonly files: FilesService) {}

  @Post('crop')
  @HttpCode(200)
  @UseInterceptors(FileInterceptor('file'))
  @ApiOperation({
    summary: 'Crop pages by trimming margins (in PDF points, 1pt = 1/72 inch)',
    description:
      'Cropping hides, it does not remove: what is cut off stays in the file, and any editor can show it again.',
  })
  @ApiConsumes('multipart/form-data', 'application/json')
  @ApiBody({
    schema: {
      type: 'object',
      properties: {
        file: { type: 'string', format: 'binary' },
        options: {
          type: 'string',
          description: 'JSON: { marginPoints: { top, right, bottom, left }, pages? }',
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
      CropOptionsSchema,
      cropPdf,
      'cropped',
    );
  }
}
