// SPDX-License-Identifier: MIT OR Apache-2.0

import { readFileSync } from 'node:fs';
import { comparePlatforms } from './qualification.mjs';

const files = process.argv.slice(2);
try {
  const result = comparePlatforms(files.map((path) => JSON.parse(readFileSync(path, 'utf8'))));
  console.log(JSON.stringify(result, null, 2));
  process.exitCode = result.status === 'pass' ? 0 : 1;
} catch (error) {
  console.error(`qualification: ${error.message}`);
  process.exitCode = 1;
}
