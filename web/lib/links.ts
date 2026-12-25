export const BASE_PATH = '/pdf-everything';

const configuredConsoleOrigin = process.env.NEXT_PUBLIC_CONSOLE_ORIGIN?.replace(/\/+$/, '');

export const CONSOLE_URL = configuredConsoleOrigin
  ? `${configuredConsoleOrigin}/pdf-everything/console/`
  : process.env.NODE_ENV === 'development'
    ? 'http://localhost:3000/pdf-everything/console/'
    : '/pdf-everything/console/';

export const REPOSITORY_URL = 'https://github.com/piyush-gambhir/pdf-everything';

export function consoleToolUrl(toolId: string): string {
  return `${CONSOLE_URL}${toolId}/`;
}
