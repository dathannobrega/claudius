# Puts what was built in deploy\, where the workflows take it from
function CopyFile($from, $to) {
    cp "$from" "$to"
    if (!$?) {
        throw "Unable to copy $from to $to"
    }
}

$SDL_MAJOR_VERSION = (${env:SDL_VERSION} -split '\.')[0]

$version = Get-Content -TotalCount 1 res\version.txt

if ("$env:GITHUB_REF" -match "^refs/pull/(.*)/merge") {
    $pr_id = $matches[1];
    $version = "pr-$pr_id-$version"
}

# Create deploy file
mkdir deploy
if ("${env:COMPILER}" -eq "msvc") {
    $suffix = "windows-msvc-x64"
    CopyFile build/RelWithDebInfo/augustus.exe .
    CopyFile build/RelWithDebInfo/augustus.pdb .
    CopyFile ext\SDL$SDL_MAJOR_VERSION\SDL${SDL_MAJOR_VERSION}-${env:SDL_VERSION}\lib\x64\SDL${SDL_MAJOR_VERSION}.dll .
    CopyFile ext\SDL$SDL_MAJOR_VERSION\SDL${SDL_MAJOR_VERSION}_mixer-${env:SDL_MIXER_VERSION}\lib\x64\SDL${SDL_MAJOR_VERSION}_mixer.dll .
} elseif ("${env:COMPILER}" -eq "msvc-arm64") {
    $suffix = "windows-arm64"
    CopyFile build/augustus.exe .
    CopyFile build/augustus.pdb .
    CopyFile SDL${SDL_MAJOR_VERSION}-${env:SDL_VERSION}\build\Release\SDL${SDL_MAJOR_VERSION}.dll .
    CopyFile SDL${SDL_MAJOR_VERSION}_mixer-${env:SDL_MIXER_VERSION}\build\Release\SDL${SDL_MAJOR_VERSION}_mixer.dll .
} elseif ("${env:COMPILER}" -eq "mingw-32") {
    $suffix = "windows"
    build/cv2pdb.exe build/augustus.exe
    CopyFile build/augustus.exe .
    CopyFile build/augustus.pdb .
    CopyFile ext\SDL$SDL_MAJOR_VERSION\SDL${SDL_MAJOR_VERSION}-${env:SDL_VERSION}\i686-w64-mingw32\bin\SDL${SDL_MAJOR_VERSION}.dll .
    CopyFile ext\SDL$SDL_MAJOR_VERSION\SDL${SDL_MAJOR_VERSION}_mixer-${env:SDL_MIXER_VERSION}\i686-w64-mingw32\bin\SDL${SDL_MAJOR_VERSION}_mixer.dll .
} elseif ("${env:COMPILER}" -eq "mingw-64") {
    $suffix = "windows-64bit"
    if ($SDL_MAJOR_VERSION -eq "3") {
        $suffix = "windows-64bit-sdl3"
    }
    build/cv2pdb.exe build/augustus.exe
    CopyFile build/augustus.exe .
    CopyFile build/augustus.pdb .
    CopyFile ext\SDL$SDL_MAJOR_VERSION\SDL${SDL_MAJOR_VERSION}-${env:SDL_VERSION}\x86_64-w64-mingw32\bin\SDL${SDL_MAJOR_VERSION}.dll .
    CopyFile ext\SDL$SDL_MAJOR_VERSION\SDL${SDL_MAJOR_VERSION}_mixer-${env:SDL_MIXER_VERSION}\x86_64-w64-mingw32\bin\SDL${SDL_MAJOR_VERSION}_mixer.dll .
} else {
    throw "Unknown compiler: ${env:COMPILER}"
}

$deploy_file = "augustus-$version-$suffix.zip"

$packed_assets = $false

# FULL_PACKAGE: with all that the game needs, see .github/workflows/release.yml
if ("$env:GITHUB_REF" -match "^refs/tags/v" -or $env:FULL_PACKAGE) {
    echo "Packing the assets"

    cd .\res\asset_packer
    mkdir build
    cd build

    cmake -G "MinGW Makefiles" -DCMAKE_BUILD_TYPE=Release -D CMAKE_C_COMPILER=x86_64-w64-mingw32-gcc.exe -D CMAKE_MAKE_PROGRAM=mingw32-make.exe ..
    cmake --build . -j 4 --config Release
    if ($?) {
        .\asset_packer.exe ..\..\
        if ($?) {
            Move-Item -Path ..\..\packed_assets -Destination ..\..\..\assets
            $packed_assets = $true
        }
    }
    if (!$packed_assets) {
        echo "Unable to pack the assets. Using the original folder"
        Move-Item -Path ..\..\assets -Destination ..\..\..\
        $packed_assets = $true
    }

    cd ..\..\..

    xcopy /ei res\maps .\maps
    xcopy /ei res\manual .\manual
    7z a "deploy\$deploy_file" augustus.exe augustus.pdb SDL${SDL_MAJOR_VERSION}.dll SDL${SDL_MAJOR_VERSION}_mixer.dll assets maps manual
} else {
    7z a "deploy\$deploy_file" augustus.exe augustus.pdb SDL${SDL_MAJOR_VERSION}.dll SDL${SDL_MAJOR_VERSION}_mixer.dll
}

if (!$?) {
    throw "Unable to create $deploy_file"
}
