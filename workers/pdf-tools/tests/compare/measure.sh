#!/bin/sh
# Measures two images, each case on a new container with 1.2 processors and 2 GB.
#   sh measure.sh OLD_IMAGE NEW_IMAGE HELPER_IMAGE FOLDER > results.jsonl
# HELPER_IMAGE has Python. FOLDER holds the files that measure.py names.
set -eu
old=$1 new=$2 helper=$3 folder=$4
here=$(cd "$(dirname "$0")" && pwd)
name=pdf-tools-measure
trap 'docker rm --force $name >/dev/null 2>&1 || true' EXIT

now() { python3 -c 'import time; print(time.time())'; }
beside() {
  docker run --rm --network "container:$name" -v /sys/fs/cgroup:/cgroup:ro \
    -v "$here:/scripts:ro" -v "$folder:/files:ro" "$helper" "$@"
}

for case in "rotate, 4 pages" "merge, 4 + 6 pages" "split, 15 pages" "watermark, 6 pages" \
  "page numbers, 15 pages" "fill a form, 2 pages" "flatten a form, 6 pages" "text, 4 pages" \
  "text, 15 pages" "images, 2 small" "rotate, 492 pages" "merge, 492 + 126 pages" \
  "extract, 246 of 492" "split, 126 pages" "watermark, 492 pages" "text, 492 pages" \
  "images, 4 of 12 MP"; do
  case $case in
    *492* | *126* | *MP*) runs=5 warm=2 ;;
    *) runs=30 warm=10 ;;
  esac
  for image in "$old" "$new"; do
    docker rm --force $name >/dev/null 2>&1 || true
    docker run --detach --name $name --network none --cpus 1.2 --memory 2g "$image" >/dev/null
    group=$(docker inspect --format '{{.Id}}' $name)
    beside sh -c "for i in \$(seq 200); do wget -q -O /dev/null http://127.0.0.1:8020/ready && break; sleep 0.1; done; sleep 0.5; path=\$(find /cgroup -maxdepth 4 -type d -name '*$group*' | head -1); python3 /scripts/measure.py 8020 \$path '$case' $runs $warm /files" \
      | sed "s|^{|{\"image\": \"$image\", |"
  done
done
