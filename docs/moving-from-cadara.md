# Moving from CADara to Hinagata

Hinagata opens projects saved by CADara since 30 November 2026. You can
import an exported `.cadara` file directly. New exports use `.hinagata`.
Renaming a copy to `.cadara` lets an older app recognize the file, but
it may still be too new for that version to read.

## Backups

Choose **Export project…** to save a `.hinagata` archive. It includes the
project history and available attachments. Copying just the project folder
can leave imported files behind in the shared library.

If the export reports missing files, keep the original project, add the
files back and export again. Check the copy before deleting the original.

## In the browser

The old site and [Hinagata](https://cad.hinagata.app/) have separate libraries.
Keep the old site's data until you have checked your projects in Hinagata.

1. On the device where you used CADara, open [CADara recovery](https://maximmaxim345.github.io/cadara-recovery/)
   in the same browser and browser profile.
2. Choose **Open CADara** and export each project.
3. In Hinagata, choose **Import** and open each copy to check it.

Keep the exports as backups. Clearing site data can erase the browser's library.

## On the desktop

If your projects are in the `CADara` folder in your home directory, the
desktop app can keep using it. If both `CADara` and `Hinagata` contain
projects of your own, the app opens `Hinagata`. It never combines the
two libraries.

**The Linux Flatpak can only see the Hinagata folder.** Rename the old
folder before starting the Flatpak for the first time. On other desktop
installations the rename is optional.

1. If you already have projects in `Hinagata`, export them first. Check
   that no export reports missing files.
2. Close both apps. Back up the entire `CADara` folder, including its
   hidden `.library` folder, which holds attachments shared by projects.
3. If a `Hinagata` folder already exists, rename it to an unused name such
   as `Hinagata-backup`. Keep it intact.
4. Rename the whole `CADara` folder to `Hinagata` in your home directory.
5. Open Hinagata and check your projects. Import any projects you exported
   in step 1. Keep the backups until you have checked the imported files.

See [how the app finds the project library](specs/saved-format.md) for
details about linked folders and the example project.
