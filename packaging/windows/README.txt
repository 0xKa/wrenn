WRENN FOR WINDOWS

For Windows 11 on a 64-bit Intel or AMD processor.

Start
  1. Unzip the whole folder. Don't run Wrenn from inside the zip.
  2. Open wrenn.exe. If Windows warns you, choose More info > Run anyway: Wrenn isn't signed.
  3. Add a folder with your music.

In a terminal in this folder, .\wrenn help lists what you can control from there.

Update
  Close Wrenn and replace this folder with the new one. Your library stays.

If something goes wrong
  Close Wrenn, open wrenn-with-log.bat, and do the same thing again. Then open an issue on
  https://github.com/0xKa/wrenn/issues with wrenn-log.txt, a screenshot and what you did. The log
  can contain names of your songs and folders.

Remove
  Close Wrenn and delete this folder. To remove its library and settings too, delete
  %LOCALAPPDATA%\wrenn. Your songs aren't in there.
