### The parts list in the Parts panel of an Assembly. A part can be placed many times.

# State in place of quantities while the accepted design is still building.
parts-building = Waiting for the assembly to build…

# Error in place of quantities when the build stopped or the source model is unavailable.
parts-unavailable = No complete build is available. Check the assembly and its parts.

# Error in place of quantities for an empty, missing or broken placement or a failed pattern.
# $name: name of the assembly to check, for example Gearbox.
parts-incomplete = Check { $name } for missing or empty parts and build errors before counting.

# Error in place of quantities for an assembly imported without all its files.
# $name: name of the assembly, for example Gearbox.
parts-missing-files = The import of { $name } left out parts from other files. The list needs all parts.

# Error in place of quantities when an imported Part may have left something out.
# $name: name of the Part, for example Gearbox.
parts-import-warning = Check the import warning in { $name } before counting. The list needs a complete import.

# Error for an old placement that uses just one solid of a Part document.
# $name: name of the part, for example Side plate.
parts-body = Only one body of { $name } was placed. The list needs whole parts.

# Error in place of a parts list that would take too long to count or show.
# $placements (number): limit on all placements including assemblies, for example 10000.
# $depth (number): limit on nested assemblies, for example 64.
# $rows (number): limit on different parts and variants, for example 256.
parts-limit = The list supports up to { $placements } placements, { $depth } levels of nested assemblies and { $rows } rows. Open a smaller assembly to count its parts.

# Error when the names or parameters of the variants would make the list too large.
# $bytes (number): most bytes of labels or parameter text, for example 1000000.
# $settings (number): most settings displayed or read at once, for example 4096.
parts-labels = The list supports up to { $bytes } bytes of labels or parameter text and { $settings } settings. Open a smaller assembly to count its parts.

# Button in the heading of the Parts panel, also the title while it shows quantities. Two words.
parts-list = Parts list

# Button in the parts list heading that returns to the individual placements.
parts-back = Back

# Tip on the disabled button while a tool needs the individual placements.
parts-finish = Finish the current tool to see the parts list.

# State of the list in an assembly with no placements.
parts-empty = No parts placed yet.

# Heading of the column with the name of the source part.
parts-part = Part

# Heading of the column with the number needed of each part.
parts-quantity = Quantity

# Label below the last row, counting each placement, including the copies.
# $count (number): parts in the assembly, for example 7.
parts-total = { $count ->
    [one] 1 part in total
   *[other] { $count } parts in total
}

# Hint under the total. The list includes hidden parts and looks inside placed assemblies.
parts-included = Includes hidden parts and parts in nested assemblies.

# Label under the name of a part made inside an assembly.
# $assembly: document path of the assembly that owns it, for example /Frame.
parts-inline = In { $assembly }

# Label showing a parameter that varies between placements, below the name of the part.
# $name: name of the parameter, for example height.
# $value: value of the parameter with its unit, for example 20 mm.
parts-setting = { $name } = { $value }

# Label to distinguish two rows that would otherwise read alike even with their folder and sizes.
# $name: name of the part document, for example Pin.
# $number (number): row in this parts list, for example 3.
parts-item = { $name } (item { $number })

# Button alongside the total to save a spreadsheet of the listed parts and quantities.
parts-csv-export = Export CSV

# Heading of the column for the source folder, owning assembly and variant settings in a CSV file.
parts-csv-details = Details

# Notice after a change made the displayed quantities too old to export.
parts-csv-changed = The parts list changed. Check the new list before exporting.

# Error when a spreadsheet could lose information or the file would be too large.
# $file (number): most bytes allowed in the file, for example 1000000.
# $cell (number): most bytes allowed in one cell, for example 32000.
parts-csv-limit = Cannot export this list. A parts list can use up to { $file } bytes per file and { $cell } bytes per field, without null characters.

# Notice when the browser has begun to download the parts list.
# $name: file name of the parts list, for example Mount.csv.
parts-csv-downloading = Downloading { $name }

# Notice when the parts list has been written to a file on the desktop.
# $name: file name of the parts list, for example Mount.csv.
parts-csv-exported = Exported { $name }
