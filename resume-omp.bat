@echo off
cd /d "F:\AI Work\LabelForge"
title OMP - Resume BART session
echo Starting OMP, resuming BART session ...
"C:\Users\zheng\AppData\Local\omp\omp.exe" --resume=01a26cf7-623e-777a-85fc-7435aeb3ca0a --cwd="F:\AI Work\LabelForge" @"F:\AI Work\LabelForge\.omp-resume-note.txt"
echo.
echo OMP exited with code %errorlevel%.
pause
