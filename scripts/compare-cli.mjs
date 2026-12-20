import { readFileSync } from "node:fs";
import { isDeepStrictEqual, parseArgs } from "node:util";

const CASE_FIELDS = ["id", "status", "queryTerms", "candidates", "returned", "complete", "truncated", "selectorLeakage"];
const isObject = (value) => value !== null && typeof value === "object" && !Array.isArray(value);
const isStringArray = (value) => Array.isArray(value) && value.every((item) => typeof item === "string");

function validateReport(report, label) {
  const fail = (message) => { throw new Error(`Malformed ${label} report: ${message}`); };
  if (!isObject(report)) fail("root must be an object");
  for (const field of ["formatVersion", "split", "queryMode", "budget", "fixtureFreeze", "cases"]) {
    if (!(field in report)) fail(`missing top-level field ${field}`);
  }
  if (!Number.isInteger(report.formatVersion)) fail("formatVersion must be an integer");
  if (typeof report.split !== "string") fail("split must be a string");
  if (typeof report.queryMode !== "string") fail("queryMode must be a string");
  if (!isObject(report.budget)) fail("budget must be an object");
  if (!Number.isInteger(report.budget.limit) || report.budget.limit < 1) fail("budget.limit must be a positive integer");
  if (!Number.isInteger(report.budget.maxChars) || report.budget.maxChars < 1) fail("budget.maxChars must be a positive integer");
  if (!isObject(report.fixtureFreeze)) fail("fixtureFreeze must be an object");
  if (!Array.isArray(report.cases)) fail("cases must be an array");
  const ids = new Set();
  for (const [index, row] of report.cases.entries()) {
    if (!isObject(row)) fail(`case at index ${index} must be an object`);
    for (const field of CASE_FIELDS) {
      if (!(field in row)) fail(`case ${JSON.stringify(row.id ?? index)} is missing field ${field}`);
    }
    for (const field of Object.keys(row)) {
      if (!CASE_FIELDS.includes(field)) fail(`case ${JSON.stringify(row.id ?? index)} has unknown field ${field}`);
    }
    if (typeof row.id !== "string" || row.id.length === 0) fail(`case at index ${index} must have a non-empty string id`);
    if (ids.has(row.id)) fail(`duplicate case ID: ${row.id}`);
    ids.add(row.id);
    if (typeof row.status !== "string") fail(`case ${row.id} field status must be a string`);
    if (!isStringArray(row.queryTerms)) fail(`case ${row.id} field queryTerms must be an array of strings`);
    if (row.candidates !== null && !isStringArray(row.candidates)) {
      fail(`case ${row.id} field candidates must be null or an array of strings`);
    }
    for (const field of ["returned", "complete", "selectorLeakage"]) {
      if (!isStringArray(row[field])) fail(`case ${row.id} field ${field} must be an array of strings`);
    }
    if (typeof row.truncated !== "boolean") fail(`case ${row.id} field truncated must be a boolean`);
  }
  return new Map(report.cases.map((row) => [row.id, row]));
}

function main() {
  const { positionals } = parseArgs({ allowPositionals: true, options: {} });
  if (positionals.length !== 2) {
    throw new Error("Usage: node scripts/compare-cli.mjs <left-report.json> <right-report.json>");
  }
  const load = (file, label) => {
    let text;
    try {
      text = readFileSync(file, "utf8");
    } catch (error) {
      throw new Error(`Cannot read ${label} report ${file}: ${error.message}`);
    }
    try {
      return JSON.parse(text);
    } catch (error) {
      throw new Error(`Malformed ${label} report ${file}: invalid JSON: ${error.message}`);
    }
  };
  const [leftPath, rightPath] = positionals;
  const left = load(leftPath, "left");
  const right = load(rightPath, "right");
  const leftCases = validateReport(left, "left");
  const rightCases = validateReport(right, "right");

  let differences = 0;
  const reportDifference = (field, before, after) => {
    differences += 1;
    console.log(`REPORT DIFFERENCE field ${field}\n  before: ${JSON.stringify(before)}\n  after: ${JSON.stringify(after)}`);
  };
  for (const field of ["formatVersion", "split", "queryMode", "budget", "fixtureFreeze"]) {
    if (!isDeepStrictEqual(left[field], right[field])) reportDifference(field, left[field], right[field]);
  }
  if (left.formatVersion !== 1) throw new Error(`Unsupported report formatVersion ${left.formatVersion}`);
  if (right.formatVersion !== 1) throw new Error(`Unsupported report formatVersion ${right.formatVersion}`);

  for (const id of leftCases.keys()) {
    if (!rightCases.has(id)) {
      differences += 1;
      console.log(`CASE ${id}: missing in right report`);
    }
  }
  for (const id of rightCases.keys()) {
    if (!leftCases.has(id)) {
      differences += 1;
      console.log(`CASE ${id}: unexpected in right report`);
    }
  }
  for (const [id, leftRow] of leftCases) {
    const rightRow = rightCases.get(id);
    if (!rightRow) continue;
    for (const field of CASE_FIELDS) {
      if (!isDeepStrictEqual(leftRow[field], rightRow[field])) {
        differences += 1;
        console.log(`CASE ${id} field ${field}\n  before: ${JSON.stringify(leftRow[field])}\n  after: ${JSON.stringify(rightRow[field])}`);
      }
    }
  }
  if (differences) {
    console.log(`FAIL: ${differences} difference(s)`);
    process.exitCode = 1;
    return;
  }
  console.log(`OK: ${leftCases.size} cases match`);
}

try {
  main();
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
