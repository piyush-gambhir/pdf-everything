/** Starts the service twice for the tests of the operations: without and with a token. */
import { start } from '../image.js';

export default async function setup() {
  const services = await Promise.all([
    start({}, { args: ['serve', 'tools'] }),
    start({ WORKER_API_TOKEN: 'test-token' }, { args: ['serve', 'tools'] }),
  ]);
  process.env.PDF_TOOLS_URL = services[0].tools;
  process.env.PDF_TOOLS_GUARDED_URL = services[1].tools;
  return () => Promise.all(services.map((service) => service.stop()));
}
