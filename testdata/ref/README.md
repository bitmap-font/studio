# 정답지

`scripts/extract_ref.py`로 뽑았다. 뽑은 뒤에는 손으로 고치지 않는다.

| 파일 | 출처 | 커밋 | 라이선스 |
|---|---|---|---|
| dalmoori-graded.txt, dalmoori-other.txt | github.com/RanolP/dalmoori-font `generator/glyph/hangul-phoneme/consonant` | 897f0e7 | Apache-2.0 (THIRD_PARTY-Apache-2.0.txt), Copyright RanolP and contributors |
| iyagi-bold-16.txt | github.com/hurss/fonts `bdf/DOSIyagiBoldface-16.bdf` | 3fc1181 | MIT (아래) |

## 채점 기준
- 기준 집합(dalmoori-graded.txt): ㄱㄴㄷㄹㅁㅂㅋㅌ의 onset·coda 조각 중 잉크 폭이 5인 (자음, 그림)을 중복 없이 모은 것. 42개이고 서로 다른 그림은 41개다(ㅁ 2줄과 ㅂ 2줄이 같은 그림).
  높이는 2~6줄이다. 2~5줄만 세면 34개라서 과제의 "41종"과 맞지 않아 6줄(onset-5-8)을 포함했다.
- 문맥: side(세로모음 옆 초성), below(가로모음 위 초성), coda(받침). dalmoori가 그 그림을 쓰는 문맥들이다.
- 일치: 그 문맥 가운데 하나에서 엔진(override 끔)이 같은 상자 크기로 낸 그림이 픽셀까지 같으면 일치. 모든 문맥에서 같은지(엄격)도 함께 센다.

## DOSIyagi 라이선스 고지
```
The MIT License (MIT)
Copyright (c) 2016-2022 Damheo Lee (이담허) (leedheo@gmail.com),
with Reserved Font Name DOSMyungjo, DOSGothic, DOSSaemmul, Sam3KRFont, MiraeroNormal, and DOSIyagi,
its OTF and BDF suffix name. (e.g. DOSMyungjo OTF)

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
