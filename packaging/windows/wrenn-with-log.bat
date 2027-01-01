@echo off
rem Starts Wrenn and writes its messages to wrenn-log.txt in this folder.
"%~dp0wrenn.exe" 2> "%~dp0wrenn-log.txt"
