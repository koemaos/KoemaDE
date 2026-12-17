"""Random rules of the subset, and what libical says their first occurrences are, as the lines of
tests/events/fixtures/libical_rules.txt:  kind|dtstart|rule|dates
kind is `day` (a whole-day event, UNTIL a day) or `time` (09:00 floating, UNTIL a time)."""
import random, sys, datetime
import gi
gi.require_version('ICalGLib', '4.0')
from gi.repository import ICalGLib

random.seed(int(sys.argv[2]) if len(sys.argv) > 2 else 1)
N = int(sys.argv[1]) if len(sys.argv) > 1 else 300
WD = ['MO', 'TU', 'WE', 'TH', 'FR', 'SA', 'SU']
LIMIT = 30


def occurrences(dtstart, rrule):
    start = ICalGLib.Time.new_from_string(dtstart)
    recur = ICalGLib.Recurrence.new_from_string(rrule)
    it = ICalGLib.RecurIterator.new(recur, start)
    out = []
    while len(out) < LIMIT:
        t = it.next()
        if t is None or t.is_null_time():
            break
        out.append(f"{t.get_year():04d}-{t.get_month():02d}-{t.get_day():02d}")
        if t.get_year() > 2150:
            break
    return out


def random_rule(kind):
    freq = random.choice(['DAILY', 'WEEKLY', 'MONTHLY', 'YEARLY'])
    parts = [f'FREQ={freq}']
    if random.random() < 0.5:
        parts.append(f'INTERVAL={random.randint(2, 5)}')
    if random.random() < 0.55:
        parts.append(f'COUNT={random.randint(2, 25)}')
    elif random.random() < 0.5:
        y, m, d = random.randint(2027, 2031), random.randint(1, 12), random.randint(1, 28)
        if kind == 'day':
            parts.append(f'UNTIL={y}{m:02d}{d:02d}')
        else:
            parts.append(f'UNTIL={y}{m:02d}{d:02d}T{random.choice(["090000", "085959", "090001", "235959"])}')
    if freq == 'WEEKLY':
        if random.random() < 0.8:
            parts.append('BYDAY=' + ','.join(random.sample(WD, random.randint(1, 4))))
        if random.random() < 0.4:
            parts.append('WKST=' + random.choice(WD))
    elif freq == 'MONTHLY':
        what = random.choice(['none', 'monthday', 'nth', 'plain', 'both'])
        if what == 'monthday':
            parts.append('BYMONTHDAY=' + ','.join(str(x) for x in random.sample([1, 5, 10, 15, 28, 29, 30, 31, -1, -2, -5], random.randint(1, 3))))
        elif what == 'nth':
            parts.append('BYDAY=' + ','.join(f'{random.choice([1, 2, 3, 4, -1, -2])}{random.choice(WD)}' for _ in range(random.randint(1, 2))))
        elif what == 'plain':
            parts.append('BYDAY=' + random.choice(WD))
        elif what == 'both':
            parts.append('BYMONTHDAY=' + ','.join(str(x) for x in random.sample(range(1, 32), 6)))
            parts.append('BYDAY=' + random.choice(WD))
    elif freq == 'YEARLY':
        what = random.choice(['none', 'month', 'monthday', 'nth', 'plain'])
        if what != 'none':
            parts.append('BYMONTH=' + ','.join(str(x) for x in sorted(random.sample(range(1, 13), random.randint(1, 3)))))
        if what == 'monthday':
            parts.append('BYMONTHDAY=' + ','.join(str(x) for x in random.sample([1, 15, 29, 30, 31, -1], random.randint(1, 2))))
        elif what == 'nth':
            parts.append('BYDAY=' + f'{random.choice([1, 2, 3, 4, -1])}{random.choice(WD)}')
        elif what == 'plain':
            parts.append('BYDAY=' + random.choice(WD))
    return ';'.join(parts)


def main():
    made = 0
    attempts = 0
    while made < N and attempts < N * 20:
        attempts += 1
        kind = 'day' if made % 2 == 0 else 'time'
        rule = random_rule(kind)
        start = datetime.date(random.randint(2024, 2028), random.randint(1, 12), random.randint(1, 28))
        if random.random() < 0.3:
            for day in (31, 30, 29):
                try:
                    start = datetime.date(start.year, start.month, day)
                    break
                except ValueError:
                    continue
        suffix = '' if kind == 'day' else 'T090000'
        try:
            first = occurrences(start.strftime('%Y%m%d') + suffix, rule)
            if not first:
                continue
            # a start the rule gives: the first thing it gives, asked again from there
            start = datetime.date.fromisoformat(first[0])
            found = occurrences(start.strftime('%Y%m%d') + suffix, rule)
        except Exception as error:
            print(f'# {rule} {error}', file=sys.stderr)
            continue
        if not found or found[0] != start.isoformat():
            continue
        made += 1
        print(f'{kind}|{start.isoformat()}|{rule}|{",".join(found)}')


main()
