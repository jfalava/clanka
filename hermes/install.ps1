# Installs clanka's latest GitHub release on Windows: the clanka CLI into
# $env:CLANKA_BIN_DIR (default %LOCALAPPDATA%\clanka\bin), the Hermes plugin
# into $env:HERMES_HOME\plugins\clanka (default %LOCALAPPDATA%\hermes), and the
# soul-writer skill into ~\.agents\skills so any agent on this machine can
# interview you and write a soul, with a junction to it in
# $env:HERMES_HOME\skills, the only place Hermes looks unless its config names
# others. The release archive
# is checked against the release's SHA256SUMS before anything is installed.
# Releases are for Windows 10 2004 or later on x64, and need the Visual C++
# runtime. The binary's directory is added to the user's PATH unless
# CLANKA_NO_MODIFY_PATH is set. Then `clanka hermes refresh` gives every
# profile clanka made the new plugin and restarts the gateway; other arguments
# go to it, so `hermes\install.ps1 --no-restart` leaves the gateway running.
#
# Without a clone: irm https://clanka.jfa.dev/install.ps1 | iex
# (the docs site serves this file as it is: docs/src/pages/install.ps1.ts)
#
# From a clone, `hermes\install.ps1 -Source` builds and installs the checkout
# instead, to try a change before it is released. `-From <url>` downloads the
# archive and SHA256SUMS from <url> instead of the latest release, to try a
# build before it is released; the checksum is still checked.
#
# Runs in Windows PowerShell 5.1 and PowerShell 7. Keep it ASCII: 5.1 reads a
# file without a byte order mark in the system's ANSI code page.
#
# The script has no param block and runs in a scope of its own: through
# `irm | iex` it runs in the user's session, where a param block would reset
# the session's variables of the same names. So the session keeps its
# preferences and variables and gains no function. It reads its arguments
# itself; any but -Source and -From <url> go to `clanka hermes refresh`.
& {
    param([object[]]$Arguments)
    $Source = $false
    $From = $null
    $Rest = @()
    for ($i = 0; $i -lt $Arguments.Count; $i++) {
        $arg = [string]$Arguments[$i]
        if ($arg -ieq '-Source') {
            $Source = $true
        } elseif ($arg -ieq '-From') {
            $i++
            if ($i -ge $Arguments.Count) {
                throw '-From needs the address of an archive and its SHA256SUMS. Nothing was installed.'
            }
            $From = [string]$Arguments[$i]
        } else {
            $Rest += $arg
        }
    }

    $ErrorActionPreference = 'Stop'
    $ProgressPreference = 'SilentlyContinue'

    # The first build with every function the release's clanka.exe and _clanka.pyd
    # import: Windows 10 2004, whose DirectML 1.1.0 brought DMLCreateDevice1,
    # which ONNX Runtime imports from DirectML.dll (by ordinal 2).
    $MinimumBuild = 19041
    $Target = 'x86_64-pc-windows-msvc'

    # Puts the file `$New` at `$Path`. Windows will not replace or delete a
    # program that runs or an extension that is loaded, but lets it be renamed: the
    # old file goes aside to `.<name>.<id>.old`, the names `clanka upgrade` uses
    # too, and is deleted when nothing has it open, else by the next install.
    function Set-InstalledFile([string]$New, [string]$Path) {
        $dir = Split-Path -Parent $Path
        $name = Split-Path -Leaf $Path
        New-Item -ItemType Directory -Force -Path $dir | Out-Null
        Get-ChildItem -LiteralPath $dir -Force -Filter ".$name.*.old" | ForEach-Object {
            Remove-Item -LiteralPath $_.FullName -Force -ErrorAction SilentlyContinue
        }
        $staged = Join-Path $dir ".$name.new"
        Copy-Item -LiteralPath $New -Destination $staged -Force
        if (-not (Test-Path -LiteralPath $Path)) {
            Move-Item -LiteralPath $staged -Destination $Path
            return
        }
        $aside = Join-Path $dir (".$name." + [guid]::NewGuid().ToString('N') + '.old')
        Move-Item -LiteralPath $Path -Destination $aside
        try {
            Move-Item -LiteralPath $staged -Destination $Path
        } catch {
            Move-Item -LiteralPath $aside -Destination $Path
            throw
        }
        Remove-Item -LiteralPath $aside -Force -ErrorAction SilentlyContinue
    }

    # Adds `$Dir` to the PATH in HKCU\<$KeyPath> once. The value is read and
    # written unexpanded and keeps its type, so entries such as %USERPROFILE%\bin
    # stay as they are. Says whether it changed anything.
    function Add-ToUserPath([string]$Dir, [string]$KeyPath) {
        $key = [Microsoft.Win32.Registry]::CurrentUser.CreateSubKey($KeyPath)
        try {
            $names = $key.GetValueNames()
            $kind = [Microsoft.Win32.RegistryValueKind]::ExpandString
            $old = ''
            if ($names -contains 'Path') {
                $kind = $key.GetValueKind('Path')
                $old = $key.GetValue('Path', '', [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
            }
            $entries = @($old -split ';' | Where-Object { $_ -ne '' })
            $want = $Dir.TrimEnd('\')
            foreach ($entry in $entries) {
                $expanded = [Environment]::ExpandEnvironmentVariables($entry).TrimEnd('\')
                if ($entry.TrimEnd('\') -ieq $want -or $expanded -ieq $want) { return $false }
            }
            $key.SetValue('Path', (($entries + $Dir) -join ';'), $kind)
            return $true
        } finally {
            $key.Close()
        }
    }

    function Install-Clanka([switch]$Source, [string]$From, [string[]]$Rest) {
        $arch = $env:PROCESSOR_ARCHITEW6432
        if (-not $arch) { $arch = $env:PROCESSOR_ARCHITECTURE }
        if ($arch -ne 'AMD64') {
            throw "There is no clanka release for Windows on $arch; build it from source. Nothing was installed."
        }
        $build = [int](Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').CurrentBuildNumber
        if ($build -lt $MinimumBuild) {
            throw "clanka needs Windows 10 2004 (build $MinimumBuild) or later; this is build $build. Nothing was installed."
        }
        $system = Join-Path $env:SystemRoot 'System32'
        $runtime = 'vcruntime140.dll', 'vcruntime140_1.dll', 'msvcp140.dll', 'msvcp140_1.dll'
        $missing = @($runtime | Where-Object { -not (Test-Path -LiteralPath (Join-Path $system $_)) })
        if ($missing.Count -gt 0) {
            throw ("clanka needs the Visual C++ runtime, which is missing ($($missing -join ', ')). " +
                "Install it with: winget install --id Microsoft.VCRedist.2015+.x64 --exact`n" +
                "then run this again. Nothing was installed.")
        }

        $hermes = $env:HERMES_HOME
        if (-not $hermes) { $hermes = Join-Path $env:LOCALAPPDATA 'hermes' }
        # `hermes -p <profile>` sets HERMES_HOME to that profile's directory, so an
        # agent running this from inside Hermes would look under the profile; the
        # shared plugins and profiles live in the root above it.
        $profiles = [regex]::Match($hermes, '^(.*)[\\/]profiles[\\/]')
        if ($profiles.Success) { $hermes = $profiles.Groups[1].Value }
        $bin = $env:CLANKA_BIN_DIR
        if (-not $bin) { $bin = Join-Path $env:LOCALAPPDATA 'clanka\bin' }
        $skillsHome = $env:AGENT_SKILLS_HOME
        if (-not $skillsHome) { $skillsHome = Join-Path $HOME '.agents\skills' }

        $tmp = Join-Path ([IO.Path]::GetTempPath()) ('clanka-install-' + [guid]::NewGuid().ToString('N'))
        # What gets installed, laid out as in a release archive.
        $files = Join-Path $tmp 'release'
        New-Item -ItemType Directory -Force -Path $files | Out-Null
        try {
            if ($Source) {
                $root = Split-Path -Parent $PSScriptRoot
                if (-not $PSScriptRoot -or -not (Test-Path -LiteralPath (Join-Path $root 'Cargo.toml'))) {
                    throw '-Source builds a checkout: run hermes\install.ps1 from a clone.'
                }
                $python = $env:PYO3_PYTHON
                if (-not $python) {
                    $python = Get-ChildItem -LiteralPath (Join-Path $hermes 'tools') -Directory -Filter 'python-3.*' -ErrorAction SilentlyContinue |
                        Where-Object { $_.Name -match '^python-(\d+\.\d+\.\d+)' -and (Test-Path -LiteralPath (Join-Path $_.FullName 'python.exe')) } |
                        Sort-Object { [version]($_.Name -replace '^python-(\d+\.\d+\.\d+).*$', '$1') } |
                        Select-Object -Last 1 | ForEach-Object { Join-Path $_.FullName 'python.exe' }
                    if (-not $python) { throw "No Python under $hermes\tools; set PYO3_PYTHON to the Python Hermes runs." }
                }
                $saved = $env:PYO3_PYTHON
                try {
                    $env:PYO3_PYTHON = $python
                    & cargo build --release -p clanka-py -p clanka --manifest-path (Join-Path $root 'Cargo.toml')
                    if ($LASTEXITCODE -ne 0) { throw 'cargo build failed; nothing was installed.' }
                } finally {
                    $env:PYO3_PYTHON = $saved
                }
                $release = Join-Path $root 'target\release'
                New-Item -ItemType Directory -Force -Path (Join-Path $files 'hermes\clanka'), (Join-Path $files 'skills\soul-writer') | Out-Null
                # Windows has the Rust binary alone: the Blood CLI (cli/) is not built here yet.
                Copy-Item -LiteralPath (Join-Path $release 'clanka-engine.exe') -Destination (Join-Path $files 'clanka.exe')
                Copy-Item -LiteralPath (Join-Path $release '_clanka.dll') -Destination (Join-Path $files 'hermes\clanka\_clanka.pyd')
                Copy-Item -LiteralPath (Join-Path $root 'hermes\clanka\plugin.yaml'), (Join-Path $root 'hermes\clanka\__init__.py') -Destination (Join-Path $files 'hermes\clanka')
                Copy-Item -LiteralPath (Join-Path $root 'skills\clanka-soul-writer\SKILL.md') -Destination (Join-Path $files 'skills\soul-writer')
            } else {
                $url = $From
                if (-not $url) { $url = 'https://github.com/jfalava/clanka/releases/latest/download' }
                $url = $url.TrimEnd('/')
                $archive = "clanka-$Target.tar.gz"
                # Windows PowerShell 5.1 may not offer TLS 1.2 by default.
                [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
                Write-Host "Downloading $url/$archive"
                Invoke-WebRequest -UseBasicParsing -Uri "$url/$archive" -OutFile (Join-Path $tmp $archive)
                Invoke-WebRequest -UseBasicParsing -Uri "$url/SHA256SUMS" -OutFile (Join-Path $tmp 'SHA256SUMS')
                $expected = $null
                foreach ($line in Get-Content -LiteralPath (Join-Path $tmp 'SHA256SUMS')) {
                    $fields = $line -split '\s+', 2
                    if ($fields.Count -eq 2 -and $fields[1].TrimStart('*') -eq $archive) { $expected = $fields[0] }
                }
                $found = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $tmp $archive)).Hash
                if (-not $expected -or $found -ne $expected) {
                    if (-not $expected) { $expected = 'no entry' }
                    throw "$archive does not match the release's SHA256SUMS ($expected); nothing was installed."
                }
                # System32's tar by its full path: PowerShell would run Git's GNU tar
                # when it is first on PATH, and that reads the C: of a path as a host.
                & (Join-Path $system 'tar.exe') -xzf (Join-Path $tmp $archive) -C $files
                if ($LASTEXITCODE -ne 0) { throw "tar could not unpack $archive; nothing was installed." }
            }

            $clanka = Join-Path $bin 'clanka.exe'
            Set-InstalledFile (Join-Path $files 'clanka.exe') $clanka
            $dest = Join-Path $hermes 'plugins\clanka'
            New-Item -ItemType Directory -Force -Path $dest | Out-Null
            Copy-Item -LiteralPath (Join-Path $files 'hermes\clanka\plugin.yaml'), (Join-Path $files 'hermes\clanka\__init__.py') -Destination $dest -Force
            Set-InstalledFile (Join-Path $files 'hermes\clanka\_clanka.pyd') (Join-Path $dest '_clanka.pyd')
            $skills = Join-Path $skillsHome 'clanka-soul-writer'
            New-Item -ItemType Directory -Force -Path $skills | Out-Null
            Copy-Item -LiteralPath (Join-Path $files 'skills\soul-writer\SKILL.md') -Destination (Join-Path $skills 'SKILL.md') -Force
            # A junction, which needs no admin unlike a symbolic link, so `clanka
            # upgrade` replacing the one copy updates Hermes's too. A directory of
            # its own there may be someone's own copy and is left alone. An old
            # link goes with Delete(), which removes only the link: Remove-Item
            # on a junction can delete what it points to in Windows PowerShell 5.1.
            $link = Join-Path $hermes 'skills\clanka-soul-writer'
            New-Item -ItemType Directory -Force -Path (Join-Path $hermes 'skills') | Out-Null
            $existing = Get-Item -LiteralPath $link -Force -ErrorAction SilentlyContinue
            $linked = ''
            if (-not $existing -or $existing.LinkType) {
                if ($existing) { $existing.Delete() }
                New-Item -ItemType Junction -Path $link -Target $skills | Out-Null
                $linked = " (linked from $link)"
            } else {
                Write-Host "$link is a directory, not a link to $skills; left as it is."
            }
        } finally {
            Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
        }

        $version = & $clanka --version
        Write-Host "Installed $version to $bin, the plugin to $dest, the soul-writer skill to $skills$linked"
        if ($env:CLANKA_NO_MODIFY_PATH) {
            Write-Host "CLANKA_NO_MODIFY_PATH is set, so your PATH is unchanged; add $bin to it to run clanka."
        } elseif (Add-ToUserPath $bin 'Environment') {
            # Setting a user variable tells running programs the environment
            # changed; new terminals then see the new PATH.
            [Environment]::SetEnvironmentVariable('CLANKA_INSTALL', '1', 'User')
            [Environment]::SetEnvironmentVariable('CLANKA_INSTALL', $null, 'User')
            $env:Path = "$env:Path;$bin"
            Write-Host "Added $bin to your PATH; open a new terminal to run clanka there."
        }
        Write-Host 'Set up a companion''s profile: clanka hermes profile <profile> <soul.md>'
        # Run through `irm | iex`, this is the user's own session: put HERMES_HOME back.
        $saved = $env:HERMES_HOME
        try {
            $env:HERMES_HOME = $hermes
            & $clanka hermes refresh @Rest
            if ($LASTEXITCODE -ne 0) { throw "clanka hermes refresh failed (exit $LASTEXITCODE)." }
        } finally {
            $env:HERMES_HOME = $saved
        }
    }

    Install-Clanka -Source:$Source -From $From -Rest $Rest
} $args
