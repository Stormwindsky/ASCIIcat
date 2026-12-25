# ASCIICat

A tiny terminal engine that plays Scratch 3 (`.sb3`) projects as colored ASCII art.
By Stormwindsky. Licensed under MIT-0 OR 0BSD, at your choice.

## Build (Bazzite)
In BoxBuddy, create a Fedora box, open its terminal, then run `./build.sh` in this folder.

## Run
    ./ASCIICat-x86_64.AppImage game.sb3
    asciicat.exe game.sb3

The green flag is triggered at startup. Arrows, letters, space and mouse work. Esc quits.
A larger window or a smaller font gives more detail.

## Not supported yet
Sound, pen, on-screen variable monitors, "ask and wait", say/think bubbles,
SVG text, and visual effects other than ghost. Unknown blocks are ignored.
