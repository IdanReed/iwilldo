// Regenerates `cases.json`: what the fork's rrule@2.8.1 expands for each
// rule, the way the fork expands daily-or-coarser rules
// (`apps/slices/src/space/taskTemplates.ts` buildRecurrencePolicy): DTSTART
// is the start date's UTC midnight, the range is [from, to] at UTC
// midnight, inclusive, and an occurrence's date is its UTC date.
//
//   node generate.cjs <path to the fork's rrule package> > cases.json
//
// e.g. ~/local/projects/Ido/node_modules/.pnpm/rrule@2.8.1/node_modules/rrule
// (read-only; the fork is never modified).
const { RRule } = require(process.argv[2]);

const rules = [
  "FREQ=DAILY;INTERVAL=1",
  "RRULE:FREQ=DAILY;INTERVAL=1",
  "FREQ=DAILY;INTERVAL=2",
  "FREQ=DAILY;INTERVAL=7",
  "FREQ=DAILY;COUNT=5",
  "FREQ=DAILY;INTERVAL=3;COUNT=10",
  "FREQ=DAILY;UNTIL=20260310T220000Z",
  "FREQ=DAILY;UNTIL=20260310T050000Z",
  "FREQ=DAILY;UNTIL=20260310",
  "FREQ=DAILY;BYDAY=MO,TU,WE,TH,FR",
  "FREQ=DAILY;BYMONTH=2,3",
  "FREQ=DAILY;BYMONTHDAY=1,15,-1",
  "RRULE:FREQ=WEEKLY;INTERVAL=1",
  "RRULE:FREQ=WEEKLY;INTERVAL=1;BYDAY=MO,WE",
  "RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,TH",
  "FREQ=WEEKLY;INTERVAL=2",
  "FREQ=WEEKLY;INTERVAL=3;BYDAY=SU,SA",
  "FREQ=WEEKLY;INTERVAL=2;WKST=SU;BYDAY=SU,TU",
  "FREQ=WEEKLY;INTERVAL=2;WKST=MO;BYDAY=SU,TU",
  "FREQ=WEEKLY;BYDAY=FR;COUNT=4",
  "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR;UNTIL=20260320T000000Z",
  "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR,SA,SU",
  "RRULE:FREQ=MONTHLY;INTERVAL=1;BYMONTHDAY=5",
  "FREQ=MONTHLY",
  "FREQ=MONTHLY;INTERVAL=2",
  "FREQ=MONTHLY;BYMONTHDAY=31",
  "FREQ=MONTHLY;BYMONTHDAY=29,30",
  "FREQ=MONTHLY;BYMONTHDAY=-1",
  "FREQ=MONTHLY;BYMONTHDAY=-3",
  "FREQ=MONTHLY;BYDAY=1MO",
  "FREQ=MONTHLY;BYDAY=-1FR",
  "FREQ=MONTHLY;BYDAY=2TU,4TU",
  "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
  "FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=1,2",
  "FREQ=MONTHLY;BYDAY=SA,SU;BYMONTHDAY=1,2,3,4,5,6,7",
  "FREQ=MONTHLY;BYMONTHDAY=15;COUNT=3",
  "FREQ=MONTHLY;INTERVAL=3;BYMONTHDAY=1;UNTIL=20271231T230000Z",
  "RRULE:FREQ=YEARLY;INTERVAL=1;BYMONTH=3;BYMONTHDAY=5",
  "RRULE:FREQ=YEARLY;INTERVAL=1;BYMONTH=3;BYMONTHDAY=5;COUNT=5",
  "FREQ=YEARLY",
  "FREQ=YEARLY;INTERVAL=2",
  "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=29",
  "FREQ=YEARLY;BYMONTH=1,7",
  "FREQ=YEARLY;BYMONTH=11;BYDAY=4TH",
  "FREQ=YEARLY;BYDAY=20MO",
  "FREQ=YEARLY;BYWEEKNO=20;BYDAY=MO",
  "FREQ=YEARLY;BYWEEKNO=1,52;BYDAY=TH",
  "FREQ=YEARLY;BYYEARDAY=1,100,-1",
  "FREQ=YEARLY;BYMONTH=6;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1",
  "DTSTART:19970902T090000Z\nRRULE:FREQ=WEEKLY;BYDAY=TU",
];

const starts = [
  "2024-01-31",
  "2024-02-29",
  "2025-12-29",
  "2026-03-01",
  "2026-03-04",
  "2026-12-31",
];

const ranges = [
  ["2026-03-01", "2026-03-31"],
  ["2026-12-20", "2027-01-20"],
  ["2028-01-25", "2028-03-05"],
];
// Monthly and yearly rules also over five years.
const wide = ["2026-01-01", "2030-12-31"];

const utc = (s) => new Date(`${s}T00:00:00Z`);
const day = (d) => d.toISOString().slice(0, 10);

const cases = [];
for (const rule of rules) {
  const coarse = /FREQ=(MONTHLY|YEARLY)/.test(rule);
  for (const start of starts) {
    for (const [from, to] of coarse ? [...ranges, wide] : ranges) {
      const r = new RRule({ ...RRule.parseString(rule.trim()), dtstart: utc(start) });
      const dates = r.between(utc(from), utc(to), true).map(day);
      cases.push({ rule, start, from, to, dates });
    }
  }
}
process.stdout.write(`[\n${cases.map((c) => JSON.stringify(c)).join(",\n")}\n]\n`);
