// Crashes a worker, and checks that its caller and the next one get their answers. For an image that
// is built with `--build-arg FEATURES=crash-test`:
//   PDF_LAMBDA_IMAGE=... node service/tests/lambda/gateway.mjs node service/tests/lambda/crash.mjs
const url = process.argv.at(-1);
const render = async (text) => {
  const response = await fetch(`${url}/v1/render/html`, {
    method: 'POST',
    headers: { 'content-type': 'application/json' },
    body: JSON.stringify({ html: `<!doctype html><p>${text}</p>` }),
  });
  const body = Buffer.from(await response.arrayBuffer());
  return `${response.status} ${response.status === 200 ? body.subarray(0, 5) : body}`;
};
const answers = [];
for (const text of ['Hello', 'crash this worker', 'Hello', 'crash this worker', 'Hello']) {
  answers.push(await render(text));
}
console.log(answers.join('\n'));
const right = answers.every((answer, number) =>
  answer.startsWith(number % 2 ? '500 {"error":"render_failed"' : '200 %PDF-'),
);
process.exit(right ? 0 : 1);
