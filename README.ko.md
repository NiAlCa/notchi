<p align="center"><img src="app/res/notchi.svg" width="96" alt=""></p>

<h1 align="center">Notchi</h1>

<p align="center"><b>Windows를 위한 살아 있는 노치.</b><br>
음악, 타이머, 할 일, 파일, 배터리 상태를 화면 상단에서 한눈에 확인하세요.</p>

<p align="center">
<a href="https://github.com/NiAlCa/notchi/releases/latest"><img src="https://img.shields.io/github/v/release/NiAlCa/notchi?label=%EB%A6%B4%EB%A6%AC%EC%8A%A4&color=ff8a3d" alt="최신 릴리스"></a>
<a href="https://github.com/NiAlCa/notchi/actions/workflows/ci.yml"><img src="https://github.com/NiAlCa/notchi/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI 상태"></a>
<img src="https://img.shields.io/badge/Windows-10%20%7C%2011-7b5cff" alt="Windows 10 및 11">
<img src="https://img.shields.io/badge/x64%20%7C%20arm64-2fbeb4" alt="x64 및 arm64">
<a href="LICENSE"><img src="https://img.shields.io/badge/%EB%9D%BC%EC%9D%B4%EC%84%A0%EC%8A%A4-MIT-lightgrey" alt="MIT 라이선스"></a>
</p>

<p align="center"><a href="README.md">English</a> · <a href="README.es.md">Español</a> · <b>한국어</b></p>

<p align="center"><img src=".github/readme/notchi-en.webp" width="780" alt="시계에서 열린 노치가 음악, 포모도로, 물, 선반, 할 일을 차례로 넘기고 닫힌 뒤 헤드폰 연결 알림을 표시하는 모습"></p>

닫혀 있을 때는 배터리가 함께 표시되는 작은 시계예요. 마우스 포인터를 올리면 열리고, 휠을 돌리면 페이지가 바뀌어요. 충전기를 연결하는 등 변화가 생기면 잠시 알려준 뒤 다시 시계로 돌아가요.

- **가벼워요.** 브라우저 엔진 없이 Rust로 작성된 약 2 MB 크기의 단일 프로그램이에요. 노치가 닫혀 있고 움직임이 없을 때는 CPU 0%, 메모리 약 10 MB만 사용해요.
- **프라이버시를 지켜요.** 가사를 열 때 가사 조회를 요청하는 것 외에는 어떤 정보도 PC 밖으로 나가지 않아요.
- **방해하지 않아요.** 스스로 키보드 포커스를 가로채지 않으며, 전체 화면 게임·동영상·프레젠테이션 중에는 자동으로 숨어요.

## 설치

1. [**Rusty Files**](https://github.com/gelenmedya/rustyfiles) → **Add-ons** → **Notchi** → **Install**을 선택하세요.
2. **Open**을 누르세요.
3. 노치가 **"Windows와 함께 시작할까요?"**라고 물어요. 예 또는 아니요를 선택하세요. 나중에 언제든 바꿀 수 있어요.

업데이트는 Rusty Files가 관리하며, Notchi는 스스로 업데이트하지 않아요. 설정을 열려면 열린 노치의 톱니바퀴를 클릭하거나 작업 표시줄 트레이 아이콘을 우클릭하세요.

<details>
<summary><b>Rusty Files 없이 설치하기</b></summary>

[최신 릴리스](https://github.com/NiAlCa/notchi/releases/latest)에서 사용 중인 PC에 맞는 zip 파일(대부분 `x64`, ARM 기기는 `arm64`)을 내려받아 원하는 폴더에 압축을 풀고 `notchi.exe`를 실행하세요.

- 코드 서명이 되어 있지 않아 실행 전 Windows 경고가 나타날 수 있어요. 릴리스에 포함된 `SHA256SUMS.txt`로 다운로드를 검증할 수 있어요.
- 이 방식으로 처음 실행하면 **Windows와 함께 시작**이 켜져요. 설정 → 일반에서 끌 수 있어요.
- 새 버전 업데이트는 직접 진행해야 해요. 새 zip을 내려받아 파일을 교체하세요.

</details>

## 주요 기능

<table>
<tr>
<td width="50%"><img src=".github/readme/music-en.webp" alt="음악 페이지: 앨범 커버, 제목, 진행 막대, 재생 버튼"><br><b>음악</b><br>앨범 커버, 클릭해서 탐색할 수 있는 진행 막대, 재생 제어와 볼륨을 지원해요. Spotify, 브라우저의 YouTube 등 Windows 미디어 컨트롤에 표시되는 모든 플레이어와 함께 동작해요.</td>
<td width="50%"><img src=".github/readme/lyrics-en.webp" alt="플레이어 옆에 현재 소절이 강조 표시된 가사"><br><b>가사</b><br>노래에 맞춰 동기화된 가사를 보여줘요. 원하는 줄을 클릭하면 그 위치로 바로 이동해요.</td>
</tr>
<tr>
<td><img src=".github/readme/video-en.webp" alt="동영상 페이지: 와이드 썸네일과 10초 이동 버튼"><br><b>동영상</b><br>전체 썸네일, 10초 뒤로·앞으로 이동, 그리고 동영상 창을 맨 앞으로 가져오는 버튼을 제공해요.</td>
<td><img src=".github/readme/pomodoro-en.webp" alt="포모도로 페이지: 링, 카운트다운, 휴식 및 집중 버튼"><br><b>포모도로</b><br>원하는 시간으로 집중과 휴식을 설정하세요. 각 단계가 끝나면 소리로 알려주고 노치가 잠시 열려요.</td>
</tr>
<tr>
<td><img src=".github/readme/shelf-en.webp" alt="이미지, 문서 2개, 폴더가 놓인 선반 페이지"><br><b>선반</b><br>파일과 폴더를 노치에 끌어다 놓고, 어디로든 다시 꺼내 쓸 수 있어요. 항목을 빼도 원본 파일은 삭제되지 않아요.</td>
<td><img src=".github/readme/clipboard-en.webp" alt="최근 복사한 텍스트와 고정된 항목이 있는 클립보드 페이지"><br><b>클립보드</b><br>최근에 복사한 텍스트를 모아 보여줘요. 클릭하면 다시 복사되고, 자주 쓰는 항목은 고정할 수 있어요. 비밀번호 관리자가 비공개로 표시한 내용은 절대 저장하지 않아요.</td>
</tr>
<tr>
<td><img src=".github/readme/water-en.webp" alt="물 페이지: 오늘 마신 양, 마시기 버튼, 시간대별 차트"><br><b>물</b><br>목표 대비 오늘 마신 양, 시간대별 그래프, 그리고 선택형 알림을 제공해요.</td>
<td><img src=".github/readme/devices-en.webp" alt="컨트롤러, 마우스, 헤드폰, 키보드 배터리가 표시된 장치 페이지"><br><b>장치</b><br>Bluetooth 헤드폰·마우스, Xbox 컨트롤러, 일부 무선 마우스·키보드의 배터리를 확인해요. 직접 켜기 전까지는 꺼져 있어요.</td>
</tr>
</table>

### 플래너가 있는 할 일

할 일을 입력하고 Enter를 누르세요. 플래너를 열면 월간 달력을 보고, 할 일을 다른 날짜로 끌어다 옮기고, 시간·메모·색상 목록·반복을 설정할 수 있어요.

<p align="center"><img src=".github/readme/planner-en.webp" width="780" alt="플래너: 왼쪽 12월 달력, 오른쪽 오늘 할 일과 날짜 없는 할 일"></p>

### 잠시 알려주고 사라져요

헤드폰, 충전기, 배터리 부족, 예정된 할 일, 물 마실 시간, 인터넷 끊김·복구 알림과 볼륨, 밝기, Caps Lock, 키보드 언어 HUD를 표시해요. 원하지 않는 알림은 끌 수 있어요.

<p align="center"><img src=".github/readme/notices-en.webp" width="830" alt="여섯 가지 알림: 헤드폰 연결, 충전 중, 마우스 배터리 부족, 할 일 시간, 물 마실 시간, 볼륨"></p>

### 자리를 비웠을 때는

**Bolitas**가 시계 자리에 나타나요. 눈을 깜빡이고, 주변을 둘러보다가 잠들고, 돌아오면 반갑게 인사해요.

<p align="center"><img src=".github/readme/closed-en.webp" width="830" alt="시간, 깨어 있는 Bolitas, 잠든 Bolitas가 표시된 닫힌 노치"></p>

## 내 취향에 맞게

단색 블랙부터 리퀴드 글래스까지 다섯 가지 스타일에 더해, Rusty Files의 배경과 강조 색상을 그대로 따르는 스타일도 제공해요. 표시할 디스플레이, 크기(80%~160%), 보일 페이지와 순서를 고르거나 닫힌 노치를 얇은 선으로 줄일 수 있어요. 모든 변경 사항이 즉시 반영돼요.

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset=".github/readme/settings-dark-en.webp">
<img src=".github/readme/settings-light-en.webp" width="700" alt="설정, 모양: 다섯 가지 스타일과 리퀴드 글래스 슬라이더">
</picture>
</p>

<details>
<summary><b>모든 설정 보기</b></summary>

| 섹션 | 변경할 수 있는 항목 |
| --- | --- |
| **일반** | Windows와 함께 시작 · 마우스 올리면 열기(빠름, 보통, 느림) 또는 클릭만 · 올리면 커짐 · 우클릭 동작 · 언어 |
| **디스플레이** | 노치를 표시할 디스플레이 또는 주 디스플레이 따라가기 · 노치 크기 |
| **모양** | 스타일 및 글래스 스타일의 흐림, 투명도, 테두리, 색상, 그림자 · 미니멀 · 날짜 및 시간 형식 · 캡처·화면 공유·전체 화면에서 숨기기 |
| **페이지** | 각 페이지 켜기/끄기 및 순서 변경 · 종료 후 클립보드 기록 유지 |
| **알림 및 HUD** | 충전기, 헤드폰, 인터넷 · 볼륨, 밝기, Caps Lock, 키보드 언어 |
| **장치** | 무선 장치 배터리 읽기 · 표시줄에 표시 · 배터리 부족 알림 및 기준값 |
| **마스코트** | Bolitas 표시 여부 및 대기 시간 |
| **음악 및 동영상** | 동기화 가사 · 닫힌 노치의 이퀄라이저 및 동영상 썸네일 |
| **포모도로** | 프리셋 또는 직접 설정하는 시간과 이름 · 자동 시작 옵션 · 소리 |
| **물** | 일일 목표 및 한 번 마시는 양 · 알림 시작·종료 시간과 간격 |
| **할 일** | "시간이 됐어요" 알림 및 미루기 시간 |

</details>

## 개인정보 보호

- Notchi가 외부와 통신하는 유일한 경우는 가사를 열었을 때 [LRCLIB](https://lrclib.net)에 곡 정보(제목, 아티스트, 앨범, 길이)로 가사를 요청할 때뿐이에요.
- 관리자 권한을 요구하지 않아요.
- 입력 내용을 기록하지 않아요. Caps Lock과 키보드 언어를 표시하기 위해 키 입력을 확인하고 그대로 통과시키며, 두 HUD를 끄면 키보드를 전혀 감시하지 않아요.
- 설정과 데이터는 모두 `%APPDATA%\Notchi`에 저장돼요.

## 자주 묻는 질문

<details>
<summary><b>제가 쓰는 음악 플레이어에서도 작동하나요?</b></summary>

Windows 기본 미디어 컨트롤(빠른 설정의 볼륨 위에 나타나는 컨트롤)에 표시되는 플레이어라면 작동해요.
</details>

<details>
<summary><b>글래스 스타일은 리소스를 더 쓰나요?</b></summary>

네. 프로스트와 리퀴드 스타일은 노치 뒤 화면을 실시간으로 복사하고 그래픽 카드를 깨워 두기 때문에 약 75 MB의 메모리와 약간의 CPU를 사용해요. 가볍게 쓰려면 클래식, 스모크, 라이트 스타일을 추천해요.
</details>

<details>
<summary><b>클릭해야 할 영역을 가려요.</b></summary>

노치를 우클릭해 얇은 선으로 줄이거나, 설정 → 디스플레이에서 크기를 줄이거나 다른 디스플레이로 옮길 수 있어요. 노치 영역만 마우스 입력을 받으므로 주변 클릭은 그대로 통과해요.
</details>

<details>
<summary><b>어떻게 삭제하나요?</b></summary>

Rusty Files → Add-ons → Notchi → Remove로 제거할 수 있어요. 설정 파일은 `%APPDATA%\Notchi`에 남아 있으므로, 원하지 않으면 해당 폴더를 삭제하세요.
</details>

다른 질문이나 버그가 있나요? [이슈를 열어 주세요](https://github.com/NiAlCa/notchi/issues).

## 라이선스

[MIT](LICENSE). Notchi의 일부를 자신의 프로젝트에 사용할 경우, **NiAlCa**와 **Notchi**를 명시하고 이 저장소로 연결되는 라이선스 고지를 유지해야 해요. 위 스크린샷은 가상 데이터를 사용해 앱이 직접 그린 이미지예요.
