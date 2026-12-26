# Accessibility

Picco should be usable by everyone who wants to look after their photos,
including people who use the keyboard instead of a mouse, a screen reader,
larger text or high contrast. This page says what works today, what does not
yet, and how to tell us about a barrier.

This is a statement of intent, not a claim of conformance: Picco is a desktop
program, has not been audited, and is made by a small team.

## What works today

- **Keyboard.** The library and the viewer work without a mouse: arrows,
  Enter, Home / End, PgUp / PgDn, Esc and the shortcuts in
  [Keyboard shortcuts](README.md#keyboard-shortcuts) (also **Help → Keyboard
  Shortcuts**, F1). Tab moves between buttons and fields.
- **Screen readers.** The interface is built with egui, which describes its
  buttons, fields, sliders and lists to the system through AccessKit (AT-SPI on
  Linux, UI Automation on Windows, NSAccessibility on macOS).
- **Size.** Ctrl + and Ctrl − make the whole interface larger or smaller,
  Ctrl 0 returns it to normal.
- **Theme.** Dark, light, or as in the system (**Tools → Options… → Look**).
- **Less motion.** **Options → Animations** off turns off the flying star and
  the scrolling with weight.
- **Language.** English and Russian; new languages are welcome
  ([how to add one](crates/picco/po/README.md)).

## Known limitations

- Picco has not yet been tried with Orca, NVDA, JAWS or VoiceOver. Some
  parts are probably silent or read badly: thumbnails in the grid, the photo
  itself, effect handles drawn on the photo.
- Some things can only be done with the mouse: moving crop and effect handles
  on the photo, framing red eyes, moving the line of **Compare** (holding **\** shows the
  whole original), changing the order of photos in an album.
- There is no high-contrast theme of its own, and the system's high-contrast
  setting is not followed.
- The slideshow is always on a black background.

## Reporting a barrier

Open an [accessibility issue](https://github.com/miamibc/picco/issues/new?template=accessibility.yml) and say:

- what you wanted to do and what got in the way;
- your system (Linux and desktop, Windows, macOS) and Picco version;
- the assistive technology you use and its version, if any.

You do not need to know the cause. We read every report, answer, suggest a
workaround if there is one, and treat a barrier that stops you from doing
something at all before other work.

## Feedback

Ideas for making Picco easier to use are welcome as issues or pull requests,
including changes to this page.
