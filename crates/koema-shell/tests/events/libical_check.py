"""Reads iCalendar files with libical (through GObject introspection), which has nothing to do with
the code under test, and says what it found: one line per file,

    <path> events=<VEVENT count> errors=<count> recurrences=<events that repeat>

then one line `  alarm: <seconds>` for each alarm of the events (the seconds after the start it goes
off, negative before) and one line `  error: <text>` for each thing it did not like. Exits with 2 when libical is not
there, so the test that runs this can say it did not run.
"""
import sys

try:
    import gi

    gi.require_version("ICalGLib", "4.0")
    from gi.repository import ICalGLib
except (ImportError, ValueError):
    sys.exit(2)

for path in sys.argv[1:]:
    with open(path, encoding="utf-8", newline="") as file:
        text = file.read()
    calendar = ICalGLib.Parser.parse_string(text)
    events, repeating = 0, 0
    event = calendar.get_first_component(ICalGLib.ComponentKind.VEVENT_COMPONENT)
    errors = []
    alarms = []
    while event:
        events += 1
        if event.get_first_property(ICalGLib.PropertyKind.RRULE_PROPERTY):
            repeating += 1
        # the alarms of the event: how many seconds after its start each goes off, as libical reads
        # the trigger (negative is before)
        alarm = event.get_first_component(ICalGLib.ComponentKind.VALARM_COMPONENT)
        while alarm:
            prop = alarm.get_first_property(ICalGLib.PropertyKind.TRIGGER_PROPERTY)
            trigger = prop.get_trigger() if prop else None
            alarms.append(trigger.get_duration().as_seconds() if trigger else "none")
            lost = alarm.get_first_property(ICalGLib.PropertyKind.XLICERROR_PROPERTY)
            while lost:
                errors.append(lost.get_value_as_string() or lost.as_ical_string().strip())
                lost = alarm.get_next_property(ICalGLib.PropertyKind.XLICERROR_PROPERTY)
            alarm = event.get_next_component(ICalGLib.ComponentKind.VALARM_COMPONENT)
        event = calendar.get_next_component(ICalGLib.ComponentKind.VEVENT_COMPONENT)
    # what libical wrote into the tree where it did not understand the text
    for component in [calendar]:
        prop = component.get_first_property(ICalGLib.PropertyKind.XLICERROR_PROPERTY)
        while prop:
            errors.append(prop.get_value_as_string() or prop.as_ical_string().strip())
            prop = component.get_next_property(ICalGLib.PropertyKind.XLICERROR_PROPERTY)
    sub = calendar.get_first_component(ICalGLib.ComponentKind.ANY_COMPONENT)
    while sub:
        prop = sub.get_first_property(ICalGLib.PropertyKind.XLICERROR_PROPERTY)
        while prop:
            errors.append(prop.get_value_as_string() or prop.as_ical_string().strip())
            prop = sub.get_next_property(ICalGLib.PropertyKind.XLICERROR_PROPERTY)
        sub = calendar.get_next_component(ICalGLib.ComponentKind.ANY_COMPONENT)
    print(f"{path} events={events} errors={len(errors)} recurrences={repeating}")
    for seconds in sorted(alarms, key=str):
        print(f"  alarm: {seconds}")
    for error in errors:
        print(f"  error: {error}")
