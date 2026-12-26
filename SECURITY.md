# Security

Picco only reads and writes the folders you add to it and the ones you export
to, and goes online only to look for and download new versions from GitHub. But
it opens files from anywhere: photos, videos and `.picasa.ini` files. If a file
can make Picco crash, hang, or touch files it should not, that is a security
problem. So is an update that gets in with a wrong checksum, or an AI agent
connected through `picco mcp` that gets at photos outside the library or changes
the photos themselves.

Please open an [issue](https://github.com/miamibc/picco/issues/new) that says
what kind of file and what goes wrong, but leave out the file itself and the
exact steps; we will agree in the issue on how to pass them on privately. You
will get an answer within a few days.

Only the latest release gets fixes.
