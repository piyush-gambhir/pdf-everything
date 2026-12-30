#!/usr/bin/env bash
# Build a Lambda image, push it to ECR and deploy it behind an alias-qualified
# function URL that streams replies.
#
#   bash workers/deploy-lambda.sh pdf-everything    # renders HTML and Markdown
#   bash workers/deploy-lambda.sh pdf-worker        # the same with Chromium
#   bash workers/deploy-lambda.sh pdf-core-worker   # the TypeScript operations
#
# Settings come from service/.env.deploy.lambda, or from
# workers/<worker>/.env.deploy.lambda; copy the .env.deploy.example next to it. AWS credentials come from the environment or
# the AWS CLI's credential files. See workers/DEPLOYMENT.md.

set -euo pipefail

WORKERS_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO_DIR="$(cd "${WORKERS_DIR}/.." && pwd)"
WORKER="${1:-}"

# Per-worker build and auth settings. TOKEN_VAR is the worker's own token
# variable; TOKEN_HEADER is the request header that carries it.
CONFIG_DIR="${WORKERS_DIR}/${WORKER}"
case "$WORKER" in
  pdf-everything)
    CONFIG_DIR="${REPO_DIR}/service"
    BUILD_CONTEXT="${REPO_DIR}/service"
    DOCKERFILE="${REPO_DIR}/service/Dockerfile"
    BUILD_TARGET="lambda"
    TOKEN_VAR="API_TOKEN"
    TOKEN_HEADER="Authorization"
    TOKEN_REQUIRED=false
    ;;
  pdf-worker)
    BUILD_CONTEXT="${WORKERS_DIR}/pdf-worker"
    DOCKERFILE="${WORKERS_DIR}/pdf-worker/deploy/lambda/Dockerfile"
    BUILD_TARGET=""
    TOKEN_VAR="API_TOKEN"
    TOKEN_HEADER="Authorization"
    TOKEN_REQUIRED=false
    ;;
  pdf-core-worker)
    BUILD_CONTEXT="$REPO_DIR"
    DOCKERFILE="${WORKERS_DIR}/pdf-core-worker/Dockerfile"
    BUILD_TARGET="lambda"
    TOKEN_VAR="WORKER_API_TOKEN"
    TOKEN_HEADER="Authorization"
    TOKEN_REQUIRED=false
    ;;
  *)
    echo "usage: bash workers/deploy-lambda.sh <pdf-everything|pdf-worker|pdf-core-worker>" >&2
    exit 2
    ;;
esac

ENV_FILE="${CONFIG_DIR}/.env.deploy.lambda"
if [[ ! -f "$ENV_FILE" ]]; then
  echo "error: ${ENV_FILE} not found." >&2
  echo "       copy the .env.deploy.example next to it and fill in the AWS values." >&2
  exit 1
fi

set -a
# shellcheck disable=SC1090
source "$ENV_FILE"
set +a

: "${AWS_REGION:?set AWS_REGION in ${ENV_FILE}}"
: "${ECR_REPOSITORY:?set ECR_REPOSITORY in ${ENV_FILE} (e.g. pdf-everything-${WORKER})}"
: "${FUNCTION_NAME:?set FUNCTION_NAME in ${ENV_FILE}}"
: "${LAMBDA_EXECUTION_ROLE_ARN:?set LAMBDA_EXECUTION_ROLE_ARN in ${ENV_FILE}}"

ARCHITECTURE="${ARCHITECTURE:-arm64}"
MEMORY_MB="${MEMORY_MB:-}"
TIMEOUT_S="${TIMEOUT_S:-}"
FUNCTION_URL_AUTH="${FUNCTION_URL_AUTH:-AWS_IAM}"
INVOKE_MODE="${INVOKE_MODE:-RESPONSE_STREAM}"
IMAGE_DIGEST="${IMAGE_DIGEST:-}"
ALIAS_NAME="${ALIAS_NAME:-live}"
LOG_RETENTION_DAYS="${LOG_RETENTION_DAYS:-30}"
TOKEN="${!TOKEN_VAR:-}"

case "$ARCHITECTURE" in
  arm64)  DOCKER_PLATFORM="linux/arm64" ;;
  x86_64) DOCKER_PLATFORM="linux/amd64" ;;
  *) echo "error: ARCHITECTURE must be arm64 or x86_64 (got '$ARCHITECTURE')" >&2; exit 1 ;;
esac

case "$FUNCTION_URL_AUTH" in
  AWS_IAM | NONE) ;;
  *) echo "error: FUNCTION_URL_AUTH must be AWS_IAM or NONE (got '$FUNCTION_URL_AUTH')" >&2; exit 1 ;;
esac

# The program (or the Lambda Web Adapter of the older images) and the function URL must agree on
# the mode. Both read AWS_LWA_INVOKE_MODE.
case "$INVOKE_MODE" in
  RESPONSE_STREAM) ADAPTER_MODE="response_stream" ;;
  BUFFERED)        ADAPTER_MODE="buffered" ;;
  *) echo "error: INVOKE_MODE must be RESPONSE_STREAM or BUFFERED (got '$INVOKE_MODE')" >&2; exit 1 ;;
esac

# An AWS_IAM caller signs the request in the Authorization header, so a worker
# that reads its token from that header cannot also require one.
if [[ -n "$TOKEN" && "$FUNCTION_URL_AUTH" == "AWS_IAM" && "$TOKEN_HEADER" == "Authorization" ]]; then
  echo "error: ${TOKEN_VAR} cannot be combined with FUNCTION_URL_AUTH=AWS_IAM: the caller's" >&2
  echo "       SigV4 signature and the bearer token both need the Authorization header." >&2
  echo "       Leave ${TOKEN_VAR} unset (IAM decides who may call), or use FUNCTION_URL_AUTH=NONE." >&2
  exit 1
fi
if [[ "$FUNCTION_URL_AUTH" == "NONE" && -z "$TOKEN" && "$TOKEN_REQUIRED" == false ]]; then
  echo "warning: FUNCTION_URL_AUTH=NONE without ${TOKEN_VAR}: anyone with the URL can call this worker." >&2
fi

if [[ -n "$IMAGE_DIGEST" && ! "$IMAGE_DIGEST" =~ ^sha256:[0-9a-f]{64}$ ]]; then
  echo "error: IMAGE_DIGEST must be sha256:<64 hex digits> (got '$IMAGE_DIGEST')" >&2
  exit 1
fi

umask 077
SCRATCH="$(mktemp -d)"
trap 'rm -rf "$SCRATCH"' EXIT

# Variables this script owns on the function; all others are left as they are.
MANAGED_ENV="$(TOKEN_VAR="$TOKEN_VAR" TOKEN="$TOKEN" ADAPTER_MODE="$ADAPTER_MODE" node -e '
  const managed = { AWS_LWA_INVOKE_MODE: process.env.ADAPTER_MODE };
  if (process.env.TOKEN) managed[process.env.TOKEN_VAR] = process.env.TOKEN;
  process.stdout.write(JSON.stringify(managed));
')"
export MANAGED_ENV

ACCOUNT_ID="$(aws sts get-caller-identity --query Account --output text)"
ECR_REGISTRY="${ACCOUNT_ID}.dkr.ecr.${AWS_REGION}.amazonaws.com"
ECR_URI="${ECR_REGISTRY}/${ECR_REPOSITORY}"

echo "==> ${WORKER} | account ${ACCOUNT_ID} | region ${AWS_REGION} | arch ${ARCHITECTURE}"

# Checks that need the existing function run before anything is built or changed.
FUNCTION_EXISTS=false
if aws lambda get-function --function-name "$FUNCTION_NAME" --region "$AWS_REGION" >/dev/null 2>&1; then
  FUNCTION_EXISTS=true
  EXISTING="$(aws lambda get-function-configuration \
    --function-name "$FUNCTION_NAME" --region "$AWS_REGION" \
    --query "[Architectures[0], Environment.Variables.${TOKEN_VAR} != \`null\`]" --output text)"
  read -r CURRENT_ARCH HAS_TOKEN <<<"$EXISTING"
  if [[ "$CURRENT_ARCH" != "$ARCHITECTURE" ]]; then
    echo "error: ${FUNCTION_NAME} is ${CURRENT_ARCH}, not ${ARCHITECTURE}; set ARCHITECTURE=${CURRENT_ARCH}." >&2
    exit 1
  fi
  # A token already on the function would lock out IAM-signed callers.
  if [[ "$FUNCTION_URL_AUTH" == "AWS_IAM" && "$TOKEN_HEADER" == "Authorization" && "$HAS_TOKEN" == "True" ]]; then
    echo "error: ${FUNCTION_NAME} has ${TOKEN_VAR} set, which IAM-signed callers cannot send." >&2
    echo "       Remove it from the function's environment first; nothing was changed." >&2
    exit 1
  fi
  if [[ "$TOKEN_REQUIRED" == true && -z "$TOKEN" && "$HAS_TOKEN" != "True" ]]; then
    echo "error: ${FUNCTION_NAME} has no ${TOKEN_VAR}; set it in ${ENV_FILE}." >&2
    exit 1
  fi
elif [[ "$TOKEN_REQUIRED" == true && -z "$TOKEN" ]]; then
  echo "error: set ${TOKEN_VAR} in ${ENV_FILE}; ${WORKER} does not start without it." >&2
  exit 1
fi

if [[ -z "$IMAGE_DIGEST" ]]; then
  if ! aws ecr describe-repositories --repository-names "$ECR_REPOSITORY" --region "$AWS_REGION" >/dev/null 2>&1; then
    echo "==> Creating ECR repository ${ECR_REPOSITORY}"
    aws ecr create-repository --repository-name "$ECR_REPOSITORY" --region "$AWS_REGION" >/dev/null
  fi

  echo "==> Logging in to ECR"
  aws ecr get-login-password --region "$AWS_REGION" \
    | docker login --username AWS --password-stdin "$ECR_REGISTRY"

  GIT_SHA="$(git -C "$REPO_DIR" rev-parse --short HEAD 2>/dev/null || echo manual)"
  TAG="${GIT_SHA}-$(date -u +%Y%m%d%H%M%S)"
  echo "==> Building and pushing ${ECR_URI}:${TAG}"
  docker buildx build \
    --platform "$DOCKER_PLATFORM" \
    --provenance=false \
    --sbom=false \
    --file "$DOCKERFILE" \
    ${BUILD_TARGET:+--target "$BUILD_TARGET"} \
    --tag "${ECR_URI}:${TAG}" \
    --metadata-file "${SCRATCH}/build.json" \
    --push \
    "$BUILD_CONTEXT"
  IMAGE_DIGEST="$(node -e '
    const meta = JSON.parse(require("node:fs").readFileSync(process.argv[1], "utf8"));
    process.stdout.write(meta["containerimage.digest"] ?? "");
  ' "${SCRATCH}/build.json")"
  if [[ ! "$IMAGE_DIGEST" =~ ^sha256:[0-9a-f]{64}$ ]]; then
    echo "error: the build reported no image digest." >&2
    exit 1
  fi

  # What the registry has now, under the tag: Lambda refuses an index, which a build with an
  # attestation makes.
  PUSHED="$(docker buildx imagetools inspect "${ECR_URI}:${TAG}" --raw | node -e '
    const manifest = JSON.parse(require("node:fs").readFileSync(0, "utf8"));
    process.stdout.write(manifest.manifests ? "index" : manifest.layers ? "image" : "unknown");
  ')"
  if [[ "$PUSHED" != image ]]; then
    echo "error: ${ECR_URI}:${TAG} is an image ${PUSHED}, and Lambda only takes the manifest of one" >&2
    echo "       image. The function was not changed. Build without attestations" >&2
    echo "       (--provenance=false --sbom=false) and for one platform." >&2
    exit 1
  fi
  echo "==> Pushed a plain image manifest"
fi

MEDIA_TYPE="$(aws ecr describe-images \
  --repository-name "$ECR_REPOSITORY" \
  --image-ids "imageDigest=${IMAGE_DIGEST}" \
  --region "$AWS_REGION" \
  --query 'imageDetails[0].imageManifestMediaType' \
  --output text)"
case "$MEDIA_TYPE" in
  application/vnd.docker.distribution.manifest.v2+json | application/vnd.oci.image.manifest.v1+json) ;;
  *)
    echo "error: ${ECR_URI}@${IMAGE_DIGEST} is '${MEDIA_TYPE}', not a single-platform image." >&2
    echo "       Lambda needs one platform's manifest; see workers/DEPLOYMENT.md." >&2
    exit 1
    ;;
esac
IMAGE_URI="${ECR_URI}@${IMAGE_DIGEST}"
echo "==> Image ${IMAGE_URI}"

# Writes the function's current variables plus the managed ones to
# environment.json and prints the revision they were read at.
merged_environment() {
  aws lambda get-function-configuration \
    --function-name "$FUNCTION_NAME" \
    --region "$AWS_REGION" \
    --query '{revision: RevisionId, variables: Environment.Variables, error: Environment.Error}' \
    --output json \
  | node -e '
    let input = "";
    process.stdin.on("data", (chunk) => (input += chunk)).on("end", () => {
      const { revision, variables, error } = JSON.parse(input);
      if (error) {
        console.error(`error: cannot read the function environment (${error.ErrorCode}); nothing was changed.`);
        process.exit(1);
      }
      const merged = { ...(variables ?? {}), ...JSON.parse(process.env.MANAGED_ENV) };
      require("node:fs").writeFileSync(process.argv[1], JSON.stringify({ Variables: merged }));
      process.stdout.write(revision);
    });
  ' "${SCRATCH}/environment.json"
}

current_revision() {
  aws lambda get-function-configuration \
    --function-name "$FUNCTION_NAME" \
    --region "$AWS_REGION" \
    --query RevisionId \
    --output text
}

SET_ENVIRONMENT="${SCRATCH}/environment.json"

if [[ "$FUNCTION_EXISTS" == true ]]; then
  # Configuration first: the adapter's invoke mode is in the environment, and the
  # code update below should start under the mode the URLs will use.
  SET_MEMORY="$MEMORY_MB" SET_TIMEOUT="$TIMEOUT_S"
  CONFIG_ARGS=()
  [[ -n "$MEMORY_MB" ]] && CONFIG_ARGS+=(--memory-size "$MEMORY_MB")
  [[ -n "$TIMEOUT_S" ]] && CONFIG_ARGS+=(--timeout "$TIMEOUT_S")
  REVISION="$(merged_environment)"
  CONFIG_ARGS+=(--environment "file://${SET_ENVIRONMENT}")
  echo "==> Updating function configuration (other environment variables kept)"
  aws lambda update-function-configuration \
    --function-name "$FUNCTION_NAME" \
    --revision-id "$REVISION" \
    "${CONFIG_ARGS[@]}" \
    --region "$AWS_REGION" >/dev/null
  aws lambda wait function-updated --function-name "$FUNCTION_NAME" --region "$AWS_REGION"

  # A URL on the unqualified function serves $LATEST, which now runs under the
  # new mode. Switch it at once: until then its replies break.
  if LATEST_MODE="$(aws lambda get-function-url-config --function-name "$FUNCTION_NAME" \
      --region "$AWS_REGION" --query InvokeMode --output text 2>/dev/null)" \
      && [[ "$LATEST_MODE" != "$INVOKE_MODE" ]]; then
    echo "==> Switching the unqualified function URL to ${INVOKE_MODE} (it serves \$LATEST)"
    if ! aws lambda update-function-url-config \
        --function-name "$FUNCTION_NAME" \
        --invoke-mode "$INVOKE_MODE" \
        --region "$AWS_REGION" >/dev/null; then
      echo "error: replies through the unqualified URL break until its mode matches. Run:" >&2
      echo "       aws lambda update-function-url-config --function-name ${FUNCTION_NAME} --invoke-mode ${INVOKE_MODE} --region ${AWS_REGION}" >&2
      exit 1
    fi
  fi

  echo "==> Updating function code: ${FUNCTION_NAME}"
  aws lambda update-function-code \
    --function-name "$FUNCTION_NAME" \
    --image-uri "$IMAGE_URI" \
    --revision-id "$(current_revision)" \
    --region "$AWS_REGION" >/dev/null
  aws lambda wait function-updated --function-name "$FUNCTION_NAME" --region "$AWS_REGION"
else
  echo "==> Creating function: ${FUNCTION_NAME}"
  # Chromium needs far more than the engine of pdf-everything.
  DEFAULT_MEMORY=2048
  [[ "$WORKER" == pdf-everything ]] && DEFAULT_MEMORY=1024
  SET_MEMORY="${MEMORY_MB:-$DEFAULT_MEMORY}" SET_TIMEOUT="${TIMEOUT_S:-90}"
  node -e '
    require("node:fs").writeFileSync(
      process.argv[1],
      JSON.stringify({ Variables: JSON.parse(process.env.MANAGED_ENV) }),
    );
  ' "$SET_ENVIRONMENT"
  aws lambda create-function \
    --function-name "$FUNCTION_NAME" \
    --package-type Image \
    --code "ImageUri=${IMAGE_URI}" \
    --role "$LAMBDA_EXECUTION_ROLE_ARN" \
    --architectures "$ARCHITECTURE" \
    --memory-size "$SET_MEMORY" \
    --timeout "$SET_TIMEOUT" \
    --environment "file://${SET_ENVIRONMENT}" \
    --region "$AWS_REGION" >/dev/null
  aws lambda wait function-active-v2 --function-name "$FUNCTION_NAME" --region "$AWS_REGION"
  aws lambda wait function-updated --function-name "$FUNCTION_NAME" --region "$AWS_REGION"
fi

read -r REVISION CODE_SHA256 < <(aws lambda get-function-configuration \
    --function-name "$FUNCTION_NAME" \
    --region "$AWS_REGION" \
    --query '{revision: RevisionId, code: CodeSha256, memory: MemorySize, timeout: Timeout, variables: Environment.Variables}' \
    --output json \
  | SET_MEMORY="$SET_MEMORY" SET_TIMEOUT="$SET_TIMEOUT" node -e '
    let input = "";
    process.stdin.on("data", (chunk) => (input += chunk)).on("end", () => {
      const fs = require("node:fs");
      const now = JSON.parse(input);
      const sorted = (map) => JSON.stringify(Object.entries(map ?? {}).sort());
      const changed = [];
      if (process.env.SET_MEMORY && now.memory !== Number(process.env.SET_MEMORY)) changed.push("memory");
      if (process.env.SET_TIMEOUT && now.timeout !== Number(process.env.SET_TIMEOUT)) changed.push("timeout");
      const sent = JSON.parse(fs.readFileSync(process.argv[1], "utf8")).Variables;
      if (sorted(now.variables) !== sorted(sent)) changed.push("environment");
      if (changed.length) {
        console.error(`error: the function changed during the deploy (${changed.join(", ")}); nothing was published.`);
        process.exit(1);
      }
      process.stdout.write(`${now.revision} ${now.code}\n`);
    });
  ' "$SET_ENVIRONMENT" || echo)
if [[ -z "${REVISION:-}" || -z "${CODE_SHA256:-}" ]]; then
  echo "error: could not confirm the function's configuration; nothing was published." >&2
  exit 1
fi
VERSION="$(aws lambda publish-version \
  --function-name "$FUNCTION_NAME" \
  --revision-id "$REVISION" \
  --code-sha256 "$CODE_SHA256" \
  --description "${IMAGE_DIGEST}" \
  --region "$AWS_REGION" \
  --query Version \
  --output text)"
aws lambda wait published-version-active --function-name "$FUNCTION_NAME" --qualifier "$VERSION" --region "$AWS_REGION"
RESOLVED="$(aws lambda get-function \
  --function-name "$FUNCTION_NAME" \
  --qualifier "$VERSION" \
  --region "$AWS_REGION" \
  --query Code.ResolvedImageUri \
  --output text)"
if [[ "$RESOLVED" != *"@${IMAGE_DIGEST}" ]]; then
  echo "error: version ${VERSION} runs ${RESOLVED}, not ${IMAGE_DIGEST}." >&2
  exit 1
fi
echo "==> Published version ${VERSION}"

PREVIOUS_VERSION=""
if ALIAS="$(aws lambda get-alias --function-name "$FUNCTION_NAME" --name "$ALIAS_NAME" \
    --region "$AWS_REGION" \
    --query '[FunctionVersion, RevisionId, length(keys(RoutingConfig.AdditionalVersionWeights || `{}`))]' \
    --output text 2>/dev/null)"; then
  read -r PREVIOUS_VERSION ALIAS_REVISION ALIAS_WEIGHTS <<<"$ALIAS"
  if [[ "$ALIAS_WEIGHTS" != "0" ]]; then
    echo "error: alias ${ALIAS_NAME} splits traffic across versions; move it by hand." >&2
    echo "       Version ${VERSION} is published and ready." >&2
    exit 1
  fi
  echo "==> Moving alias ${ALIAS_NAME}: ${PREVIOUS_VERSION} -> ${VERSION}"
  aws lambda update-alias \
    --function-name "$FUNCTION_NAME" \
    --name "$ALIAS_NAME" \
    --function-version "$VERSION" \
    --revision-id "$ALIAS_REVISION" \
    --region "$AWS_REGION" >/dev/null
else
  echo "==> Creating alias ${ALIAS_NAME} -> ${VERSION}"
  aws lambda create-alias \
    --function-name "$FUNCTION_NAME" \
    --name "$ALIAS_NAME" \
    --function-version "$VERSION" \
    --region "$AWS_REGION" >/dev/null
fi

# Callers use the alias's URL: it moves only when this script moves the alias.
if URL_CONFIG="$(aws lambda get-function-url-config --function-name "$FUNCTION_NAME" \
    --qualifier "$ALIAS_NAME" --region "$AWS_REGION" \
    --query '[AuthType, InvokeMode]' --output text 2>/dev/null)"; then
  read -r CURRENT_AUTH CURRENT_MODE <<<"$URL_CONFIG"
  if [[ "$CURRENT_AUTH" != "$FUNCTION_URL_AUTH" || "$CURRENT_MODE" != "$INVOKE_MODE" ]]; then
    echo "==> Updating function URL (${ALIAS_NAME}): ${CURRENT_AUTH}/${CURRENT_MODE} -> ${FUNCTION_URL_AUTH}/${INVOKE_MODE}"
    aws lambda update-function-url-config \
      --function-name "$FUNCTION_NAME" \
      --qualifier "$ALIAS_NAME" \
      --auth-type "$FUNCTION_URL_AUTH" \
      --invoke-mode "$INVOKE_MODE" \
      --region "$AWS_REGION" >/dev/null
  fi
else
  echo "==> Creating function URL (${ALIAS_NAME}, auth ${FUNCTION_URL_AUTH}, ${INVOKE_MODE})"
  aws lambda create-function-url-config \
    --function-name "$FUNCTION_NAME" \
    --qualifier "$ALIAS_NAME" \
    --auth-type "$FUNCTION_URL_AUTH" \
    --invoke-mode "$INVOKE_MODE" \
    --region "$AWS_REGION" >/dev/null
fi

if aws lambda get-function-url-config --function-name "$FUNCTION_NAME" --region "$AWS_REGION" >/dev/null 2>&1; then
  echo "    note: the unqualified function URL changes with every deploy; move callers to the ${ALIAS_NAME} URL."
fi

# A public URL needs both actions granted to everyone, each in its own statement.
grant_public() {
  local sid="$1" action="$2" output
  shift 2
  if ! output="$(aws lambda add-permission \
      --function-name "$FUNCTION_NAME" \
      --qualifier "$ALIAS_NAME" \
      --statement-id "$sid" \
      --action "$action" \
      --principal '*' \
      "$@" \
      --region "$AWS_REGION" 2>&1 >/dev/null)"; then
    if [[ "$output" == *ResourceConflictException* ]]; then
      echo "    ${action} for everyone: already granted"
    else
      echo "$output" >&2
      exit 1
    fi
  fi
}
if [[ "$FUNCTION_URL_AUTH" == "NONE" ]]; then
  echo "==> Allowing public calls through the function URL"
  grant_public FunctionURLAllowPublicAccess lambda:InvokeFunctionUrl --function-url-auth-type NONE
  grant_public FunctionURLAllowInvokeAction lambda:InvokeFunction --invoked-via-function-url
fi

# Lambda's own log group never expires its logs by default.
if [[ "$LOG_RETENTION_DAYS" != "0" ]]; then
  LOG_GROUP="$(aws lambda get-function-configuration --function-name "$FUNCTION_NAME" \
    --region "$AWS_REGION" --query LoggingConfig.LogGroup --output text)"
  [[ -z "$LOG_GROUP" || "$LOG_GROUP" == "None" ]] && LOG_GROUP="/aws/lambda/${FUNCTION_NAME}"
  if ! output="$(aws logs create-log-group --log-group-name "$LOG_GROUP" --region "$AWS_REGION" 2>&1)" \
      && [[ "$output" != *ResourceAlreadyExistsException* ]]; then
    echo "warning: could not create log group ${LOG_GROUP}: ${output}" >&2
  elif ! output="$(aws logs put-retention-policy --log-group-name "$LOG_GROUP" \
      --retention-in-days "$LOG_RETENTION_DAYS" --region "$AWS_REGION" 2>&1)"; then
    echo "warning: could not set ${LOG_RETENTION_DAYS}-day retention on ${LOG_GROUP}: ${output}" >&2
  else
    echo "==> Log retention: ${LOG_RETENTION_DAYS} days on ${LOG_GROUP}"
  fi
fi

FUNCTION_URL="$(aws lambda get-function-url-config --function-name "$FUNCTION_NAME" \
  --qualifier "$ALIAS_NAME" --region "$AWS_REGION" --query FunctionUrl --output text)"
FUNCTION_ARN="arn:aws:lambda:${AWS_REGION}:${ACCOUNT_ID}:function:${FUNCTION_NAME}"

echo
echo "==> Deployed ${WORKER}."
echo "    image:        ${IMAGE_URI}"
echo "    version:      ${VERSION}"
echo "    alias:        ${ALIAS_NAME} -> ${VERSION}"
if [[ -n "$PREVIOUS_VERSION" ]]; then
  echo "    roll back:    aws lambda update-alias --function-name ${FUNCTION_NAME} --name ${ALIAS_NAME} --function-version ${PREVIOUS_VERSION} --region ${AWS_REGION}"
  # A version deployed before this script managed the mode has no variable: the
  # adapter then buffers.
  PREVIOUS_MODE="$(aws lambda get-function-configuration --function-name "$FUNCTION_NAME" \
    --qualifier "$PREVIOUS_VERSION" --region "$AWS_REGION" \
    --query Environment.Variables.AWS_LWA_INVOKE_MODE --output text)"
  MODE_NOTE=""
  if [[ "$PREVIOUS_MODE" == "None" ]]; then
    PREVIOUS_MODE="buffered"
    MODE_NOTE=" (version ${PREVIOUS_VERSION} has no AWS_LWA_INVOKE_MODE; assumed buffered)"
  fi
  if [[ "$PREVIOUS_MODE" != "$ADAPTER_MODE" ]]; then
    PREVIOUS_URL_MODE="$([[ "$PREVIOUS_MODE" == "response_stream" ]] && echo RESPONSE_STREAM || echo BUFFERED)"
    echo "                  then${MODE_NOTE}:"
    echo "                  aws lambda update-function-url-config --function-name ${FUNCTION_NAME} --qualifier ${ALIAS_NAME} --invoke-mode ${PREVIOUS_URL_MODE} --region ${AWS_REGION}"
  fi
fi
echo "    function URL: ${FUNCTION_URL}"
echo
if [[ "$FUNCTION_URL_AUTH" == "AWS_IAM" ]]; then
  cat <<EOF
    Callers sign requests with SigV4 (service "lambda"). Give each caller's IAM role:
      {"Effect": "Allow",
       "Action": ["lambda:InvokeFunctionUrl", "lambda:InvokeFunction"],
       "Resource": ["${FUNCTION_ARN}", "${FUNCTION_ARN}:*"]}

    Smoke test with your own credentials:
      eval "\$(aws configure export-credentials --format env)"
      curl --fail-with-body --aws-sigv4 "aws:amz:${AWS_REGION}:lambda" \\
        --user "\$AWS_ACCESS_KEY_ID:\$AWS_SECRET_ACCESS_KEY" \\
        -H "x-amz-security-token: \$AWS_SESSION_TOKEN" \\
        "${FUNCTION_URL}health"
EOF
else
  echo "    Smoke test: curl --fail-with-body \"${FUNCTION_URL}health\""
fi
