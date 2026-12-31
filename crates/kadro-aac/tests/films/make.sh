#!/bin/sh
# Makes the films the tests play, with FFmpeg. Every speaker has a tone of its own, a
# tenth as loud as can be, and none of the films has a number for its speakers.
set -eu
cd "$(dirname "$0")"

tone() {
	printf '0.1*sin(2*PI*%s*t)' "$1"
}
long=5 # seconds
film() { # file, FFmpeg's options
	file=$1
	shift
	ffmpeg -v error -y -f lavfi -i testsrc2=s=160x90:r=10:d=$long "$@" \
		-c:v libx264 -crf 40 -g 10 -bf 0 -pix_fmt yuv420p \
		-fflags +bitexact -flags:v +bitexact -flags:a +bitexact "$file"
}

# 5.1 with speakers at the sides: FFmpeg lists them, in the head of the first file, in the
# first packet of the second one, and now and then in the last, which is in LATM.
six="$(tone 400)|$(tone 500)|$(tone 600)|$(tone 60)|$(tone 1000)|$(tone 1100)"
sides() { # file, FFmpeg's options
	file=$1
	shift
	film "$file" -f lavfi -i "aevalsrc=exprs=$six:c=5.1(side):s=48000:d=$long" \
		-c:a aac -b:a 160k -aac_coder fast "$@"
}
sides sides.mkv
sides sides.ts
sides latm.ts -mpegts_flags latm

# Windows calls LATM by another name where there are ten seconds of it.
long=10
sides longer.ts -mpegts_flags latm
long=5

# Two languages, each in a channel by itself, and no word about it.
for hz in 400 500; do
	ffmpeg -v error -y -f lavfi -i "aevalsrc=exprs=$(tone $hz):c=mono:s=48000:d=5" \
		-c:a aac -b:a 40k -aac_coder fast -flags:a +bitexact $hz.aac
done
python3 languages.py join 400.aac 500.aac both.aac
film both.ts -i both.aac -map 0 -map 1 -c:a copy
python3 languages.py unsay both.ts languages.ts
rm 400.aac 500.aac both.aac both.ts
