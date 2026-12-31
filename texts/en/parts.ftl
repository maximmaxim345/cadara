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

# Label showing a parameter that varies between placements, below the name of the part.
# $name: name of the parameter, for example height.
# $value: value of the parameter with its unit, for example 20 mm.
parts-setting = { $name } = { $value }
