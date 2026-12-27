<a id="readme-top"></a>

[![Stargazers][stars-shield]][stars-url]
[![Issues][issues-shield]][issues-url]
[![Release][release-shield]][release-url]
[![License][license-shield]][license-url]

<br />
<div align="center">
  <a href="https://github.com/Nadizin/Xwhisprz">
    <img src="assets/app_icon.png" alt="Logo Xwhisprz" width="80" height="80">
  </a>

  <h3 align="center">Xwhisprz</h3>

  <p align="center">
    Aplicativo desktop de ditado em tempo real e transcrição local para Windows, com pílula flutuante minimalista, NVIDIA Parakeet TDT e Faster-Whisper.
    <br />
    <a href="https://github.com/Nadizin/Xwhisprz/releases/latest"><strong>Baixar Release »</strong></a>
    <br />
    <br />
    <a href="https://github.com/Nadizin/Xwhisprz/issues/new?labels=bug">Reportar Bug</a>
    &middot;
    <a href="https://github.com/Nadizin/Xwhisprz/issues/new?labels=enhancement">Sugerir Melhoria</a>
  </p>
</div>

<details>
  <summary>Índice</summary>
  <ol>
    <li>
      <a href="#sobre-o-projeto">Sobre o Projeto</a>
      <ul>
        <li><a href="#feito-com">Feito Com</a></li>
      </ul>
    </li>
    <li>
      <a href="#comecando">Começando</a>
      <ul>
        <li><a href="#download">Download</a></li>
        <li><a href="#pre-requisitos">Pré-requisitos</a></li>
        <li><a href="#instalacao">Instalação</a></li>
      </ul>
    </li>
    <li><a href="#uso">Uso</a></li>
    <li><a href="#estrutura-do-projeto">Estrutura do Projeto</a></li>
    <li><a href="#licenca">Licença</a></li>
    <li><a href="#contato">Contato</a></li>
  </ol>
</details>

## Sobre o Projeto

[![Tela de modelos do Xwhisprz][product-screenshot]](https://github.com/Nadizin/Xwhisprz)

O Xwhisprz é um aplicativo local de ditado e transcrição para Windows. A ideia surgiu de uma necessidade prática: ditar em qualquer janela com baixa latência, sem depender de nuvem e com uma interface discreta inspirada na pílula flutuante do HyperWhisper.

Na prática, o programa roda como um executável nativo em Tauri v2 e Rust (`Xwhisprz.exe`), responsável pela interface, captura de áudio em 16 kHz (`cpal` + FFT), atalho global, colagem no cursor e gerenciamento da bandeja. A inferência fica isolada em um worker Python (`engine_worker.py`) iniciado em segundo plano sem janela de terminal e preso ao processo principal via Windows Job Object, evitando processos órfãos ao fechar o aplicativo.

Entre os recursos presentes no código atual estão:

* Ditado global por atalho (`Ctrl Direito` por padrão) com pílula flutuante transparente, sem roubar o foco da janela ativa, e prévia de texto em tempo real.
* Aba **Transcrever** para gravar do microfone dentro do próprio app (sem colar em outras janelas) ou enviar arquivos de áudio e vídeo, com exportação em `.txt` e `.srt`.
* Detecção automática de hardware (GPU NVIDIA, VRAM, suporte CUDA para ONNX Runtime e CTranslate2, CPU e RAM) recomendando o modelo mais rápido para a máquina.
* Suporte ao **NVIDIA Parakeet TDT 0.6B v3** (`onnx-asr`) e aos modelos **Faster-Whisper** (`Large v3 Turbo`, `Large v3`, `Medium`, `Small`, `Base` e `Tiny`), reaproveitando modelos locais em `C:\Tools\Faster-Whisper-XXL\_models` quando existentes.
* Troca explícita de modelo com barra **Aplicar modelo**, descarregando o modelo anterior da memória antes de carregar o próximo.
* Descarregamento automático por inatividade (3 minutos por padrão, ajustável entre 1, 3, 5, 10, 30 minutos ou nunca) e botão manual **Descarregar modelo** / **Carregar modelo** na aba **Modelos**, com recarga automática ao voltar a ditar ou transcrever.
* Cinco temas de interface (**Mono** como padrão, **Grafite**, **Claro**, **Meia-noite** e **Âmbar**) aplicados tanto na janela principal quanto na pílula.
* Opção **Minimizar para a bandeja ao fechar a janela** em **Configurações**. Ao desativá-la, fechar a janela encerra o aplicativo e descarrega os modelos da memória.

Vale notar que o `Parakeet TDT 0.6B v3` entrega a menor latência em GPU e já devolve pontuação, porém seu treino prioriza português europeu. Quando a prioridade for precisão em sotaques, gírias e nomes próprios do português brasileiro, vale alternar para o `Whisper Large v3 Turbo` na aba **Modelos**.

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

### Feito Com

* [![Tauri][Tauri-badge]][Tauri-url]
* [![Rust][Rust-badge]][Rust-url]
* [![React][React-badge]][React-url]
* [![TypeScript][TS-badge]][TS-url]
* [![Vite][Vite-badge]][Vite-url]
* [![Python][Python-badge]][Python-url]
* [![ONNX Runtime][Onnx-badge]][Onnx-url]
* [![Faster-Whisper][Whisper-badge]][Whisper-url]

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Começando

Se você quer apenas usar o programa, baixe os pacotes prontos na página de releases. Para compilar a partir do código-fonte no Windows ou no Linux, siga os passos abaixo.

### Download

As versões compiladas ficam em [Releases](https://github.com/Nadizin/Xwhisprz/releases/latest):

* `Xwhisprz_<versão>_x64-setup.exe`: instalador do Windows com escolha entre todos os usuários (`Arquivos de Programas`) ou apenas o usuário atual (`%LOCALAPPDATA%\Xwhisprz`). Os dados e o ambiente Python ficam em `%LOCALAPPDATA%\Xwhisprz`.
* `Xwhisprz_<versão>_x64-portable.exe`: executável portátil do Windows sem instalação. Os dados e o ambiente Python ficam na pasta `data/` ao lado do arquivo.
* `Xwhisprz_<versão>_amd64.AppImage`: pacote AppImage para Linux 64 bits. Dê permissão de execução (`chmod +x`) e abra direto.
* `Xwhisprz_<versão>_amd64.deb`: pacote instalável para Debian, Ubuntu e derivados (`sudo dpkg -i`).

Na primeira execução de qualquer pacote, o Xwhisprz extrai o worker Python embutido, detecta se há GPU NVIDIA e instala apenas as dependências necessárias (`--extra cuda` ou `--extra cpu`) via `uv` (com fallback limpo para Python 3.12 + `pip`). No Linux, o ditado global usa X11; para colagem e área de transferência automáticas instale `xclip`/`xdotool` (X11) ou `wl-clipboard`/`wtype` (Wayland), e `zenity` ou `kdialog` para os diálogos de arquivo.

### Pré-requisitos

* Windows 10 ou 11 (64 bits)
* [Python 3.12](https://www.python.org/) e [uv](https://docs.astral.sh/uv/)
* [Node.js](https://nodejs.org/) (com `npm`)
* [Rust e Cargo](https://rustup.rs/) (target `x86_64-pc-windows-gnu` ou MSVC)
* [FFmpeg](https://ffmpeg.org/) no `PATH` (ou em `C:\Tools\Faster-Whisper-XXL\ffmpeg.exe`) para transcrever arquivos fora do formato WAV 16 kHz mono
* GPU NVIDIA com driver atualizado (opcional, recomendada para inferência via CUDA)

### Instalação

1. Clone o repositório:
   ```sh
   git clone https://github.com/Nadizin/Xwhisprz.git
   cd Xwhisprz
   ```

2. Crie o ambiente Python e instale as dependências de inferência:
   ```sh
   uv sync
   ```

3. Instale as dependências do frontend:
   ```sh
   npm install
   ```

4. Gere a interface e o executável `Xwhisprz.exe`:
   ```powershell
   powershell -ExecutionPolicy Bypass -File scripts\build_exe.ps1
   ```

O script cria `Xwhisprz.exe` e copia `WebView2Loader.dll` (necessária no build `x86_64-pc-windows-gnu`) para a raiz do projeto. Em seguida, basta abrir o `Xwhisprz.exe` mantendo a pasta `.venv` e o arquivo `engine_worker.py` no mesmo diretório.

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Uso

Ao abrir o `Xwhisprz.exe`, o worker detecta o hardware e carrega o modelo configurado (ou o recomendado automaticamente). As configurações e o histórico ficam salvos em `config.json` e `history.json` ao lado do executável.

* **Ditado global:** pressione `Ctrl Direito` em qualquer janela para iniciar a gravação e ver a pílula flutuante; pressione novamente para parar, transcrever e colar no cursor (ou use o modo **Segurar para falar**). Pressione `Esc` para cancelar a gravação.
* **Atalhos alternativos:** nas configurações existem sugestões que evitam conflitos comuns do Windows (como `Alt + Space`), incluindo `Ctrl + Win`, `Ctrl + Win + Space`, `Alt Direito`, `Ctrl + Shift + Space` e `F9`, além da captura de qualquer tecla ou combinação personalizada.
* **Transcrever:** permite gravar direto no aplicativo ou arrastar arquivos `MP3`, `WAV`, `M4A`, `AAC`, `FLAC`, `OGG`, `MP4`, `MKV`, `MOV` ou `WEBM` para gerar texto editável e segmentos com timestamps, com exportação em `.txt` e `.srt`.
* **Modelos:** exibe o hardware detectado, o modelo em memória, o seletor com barra **Aplicar modelo** e os botões **Descarregar modelo** / **Carregar modelo**.
* **Histórico:** mantém até 50 transcrições recentes com latência, duração do áudio, modelo utilizado, botão para copiar e opção de desfazer após limpar.
* **Bandeja do sistema:** permite iniciar/parar o ditado, trocar de modelo, abrir configurações, centralizar a pílula ou encerrar o programa por completo.

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Estrutura do Projeto

```text
├── app/
│   ├── cuda_bootstrap.py    # Carregamento das DLLs CUDA 12 e CUDA 13 no Windows
│   ├── hardware.py          # Detecção de GPU, VRAM, CPU, RAM e recomendação de modelo
│   ├── models_catalog.py    # Catálogo de modelos e verificação de cache local
│   └── engines/             # Wrappers para Parakeet (onnx-asr) e Faster-Whisper
├── assets/                  # Ícone SVG/PNG/ICO monocromático e captura de tela
├── scripts/
│   ├── benchmark_verify.py  # Script de benchmark dos modelos em áudio local
│   ├── build_exe.ps1        # Build completo do frontend e do Xwhisprz.exe
│   └── generate_icon.py     # Geração do ICO (BMP 7 tamanhos) e PNGs do Tauri
├── src/
│   ├── components/          # Views (Transcrever, Modelos, Configurações, Histórico) e waveform
│   ├── lib/                 # Tipos TypeScript e ponte com comandos/eventos Tauri
│   ├── styles/              # Tokens de tema (5 temas), estilos do app e da pílula
│   ├── App.tsx              # Janela principal
│   └── PillApp.tsx          # Pílula flutuante transparente
├── src-tauri/
│   ├── icons/               # Ícones embutidos no executável e na bandeja
│   └── src/                 # Áudio cpal, config, bridge JSON-RPC, Win32 e watchdog
├── engine_worker.py         # Worker headless de inferência (stdin/stdout JSON-RPC)
├── pyproject.toml           # Dependências Python (onnx-asr, onnxruntime-gpu, faster-whisper)
├── package.json             # Dependências e scripts React/Vite
└── vite.config.ts           # Configuração multi-página (index.html e pill.html)
```

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Licença

Distribuído sob a licença MIT. Consulte [LICENSE](LICENSE) para mais informações.

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

## Contato

Nadizin: [github.com/Nadizin](https://github.com/Nadizin)

Link do projeto: [https://github.com/Nadizin/Xwhisprz](https://github.com/Nadizin/Xwhisprz)

<p align="right">(<a href="#readme-top">voltar ao topo</a>)</p>

<!-- MARKDOWN LINKS & IMAGES -->
[stars-shield]: https://img.shields.io/github/stars/Nadizin/Xwhisprz.svg?style=for-the-badge
[stars-url]: https://github.com/Nadizin/Xwhisprz/stargazers
[issues-shield]: https://img.shields.io/github/issues/Nadizin/Xwhisprz.svg?style=for-the-badge
[issues-url]: https://github.com/Nadizin/Xwhisprz/issues
[release-shield]: https://img.shields.io/github/v/release/Nadizin/Xwhisprz.svg?style=for-the-badge
[release-url]: https://github.com/Nadizin/Xwhisprz/releases/latest
[license-shield]: https://img.shields.io/github/license/Nadizin/Xwhisprz.svg?style=for-the-badge
[license-url]: https://github.com/Nadizin/Xwhisprz/blob/main/LICENSE
[product-screenshot]: assets/screenshot.png

[Tauri-badge]: https://img.shields.io/badge/Tauri-24C8DB?style=for-the-badge&logo=tauri&logoColor=white
[Tauri-url]: https://tauri.app/
[Rust-badge]: https://img.shields.io/badge/Rust-000000?style=for-the-badge&logo=rust&logoColor=white
[Rust-url]: https://www.rust-lang.org/
[React-badge]: https://img.shields.io/badge/React-20232A?style=for-the-badge&logo=react&logoColor=61DAFB
[React-url]: https://react.dev/
[TS-badge]: https://img.shields.io/badge/TypeScript-3178C6?style=for-the-badge&logo=typescript&logoColor=white
[TS-url]: https://www.typescriptlang.org/
[Vite-badge]: https://img.shields.io/badge/Vite-646CFF?style=for-the-badge&logo=vite&logoColor=white
[Vite-url]: https://vite.dev/
[Python-badge]: https://img.shields.io/badge/Python-3776AB?style=for-the-badge&logo=python&logoColor=white
[Python-url]: https://www.python.org/
[Onnx-badge]: https://img.shields.io/badge/ONNX%20Runtime-005CED?style=for-the-badge&logo=onnx&logoColor=white
[Onnx-url]: https://onnxruntime.ai/
[Whisper-badge]: https://img.shields.io/badge/Faster--Whisper-18181B?style=for-the-badge&logo=openai&logoColor=white
[Whisper-url]: https://github.com/SYSTRAN/faster-whisper
