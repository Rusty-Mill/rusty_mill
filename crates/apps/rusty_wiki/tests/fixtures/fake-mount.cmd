@echo off
rem Stands in for "rusty_wiki mount <store> <point>"; the store name picks what happens.
echo %2| findstr fail >nul && exit /b 3
echo %2| findstr slow >nul && (more >nul & ping -n 4 127.0.0.1 >nul & exit /b 0)
echo mounted read-only on X:
more >nul
