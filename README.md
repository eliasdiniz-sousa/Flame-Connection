<div align="center">
  <img src="./others/logo.svg" alt="Logo do Flame Connect" width="88" />
  <h1>Flame Connect</h1>
  <p>Rede virtual P2P em Rust para jogar Minecraft e jogos LAN pela internet entre Linux e Windows, com chat integrado, compartilhamento de documentos e interface adaptativa.</p>

  <p>
    <img src="https://img.shields.io/badge/version-0.2.0-ff4200?style=flat-square" alt="Versão 0.2.0" />
    <img src="https://img.shields.io/badge/rust-2021-orange?style=flat-square" alt="Rust 2021" />
    <img src="https://img.shields.io/badge/plataformas-Linux%20%7C%20Windows-22c55e?style=flat-square" alt="Linux e Windows" />
    <a href="./LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue?style=flat-square" alt="Licença MIT" /></a>
  </p>

  <p>
    <a href="#problemas-que-o-flame-connect-resolve">Problemas resolvidos</a> ·
    <a href="#soluções-entregues">Soluções</a> ·
    <a href="#arquitetura">Arquitetura</a> ·
    <a href="#instalação-e-uso">Instalação e uso</a> ·
    <a href="#configurações-e-arquivos-locais">Configurações</a> ·
    <a href="#desenvolvimento">Desenvolvimento</a>
  </p>
</div>

---

## Problemas que o Flame Connect resolve

Jogar via LAN com amigos em redes diferentes normalmente esbarra nos mesmos obstáculos: ferramentas proprietárias restritas ao Windows (como o Radmin VPN), provedores com CGNAT que impedem abrir portas no roteador, clientes pesados em Electron consumindo RAM durante o jogo e arquivos enviados por fora que saturam a conexão e derrubam o ping.

| Problema comum | Como o Flame Connect resolve |
| :--- | :--- |
| **Amigos em Linux e Windows não conseguem usar a mesma VPN LAN** | Compila nativamente em Rust para **Linux** (`/dev/net/tun` em `flame0`) e **Windows** (Wintun em `Flame Connect`) usando o mesmo protocolo. |
| **CGNAT e roteadores bloqueando conexões diretas** | Usa **Iroh (QUIC)** com *NAT hole-punching* automático para conexão P2P direta e fallback criptografado via relay público (ou relay próprio), sem abrir portas no roteador. |
| **Mundos "Abrir para LAN" do Minecraft não aparecem na VPN** | Ponte integrada escuta o multicast UDP `224.0.2.60:4445`, anuncia o mundo pela sala e sobe um proxy TCP local (`0.0.0.0:0`) para aparecer direto no menu Multiplayer. |
| **Lag no jogo ao enviar mods, mapas ou documentos** | Transferências de arquivos rodam em **streams QUIC dedicados** (fora dos datagramas UDP da VPN), em chunks de `64 KiB` direto do disco e com **limite de banda configurável (`MB/s`)**. |
| **Apps pesados consumindo CPU/RAM em segundo plano** | Binário nativo com `eframe`/`egui`, runtime Tokio enxuto de 2 threads e repintura sob demanda (ocioso em `0 Hz`, `2 Hz` conectado). |
| **Janelas quebradas em tiling WMs (Hyprland/Omarchy) ou telas pequenas** | Layout responsivo com 3 modos automáticos (`Desktop`, `SquareCompact` e `MobileNarrow`) e suporte até `340×400 px`. |
| **Timeout silencioso no Linux quando o firewall `ufw` está ativo** | Detecta automaticamente o `ufw` ativo sem regra para `flame0` e exibe aviso com o comando exato (`sudo ufw allow in on flame0`). |

---

## Soluções entregues

### Rede Virtual P2P (Sub-rede `10.77.0.0/24`)
- **Criação de sala em 1 clique:** o Host recebe `10.77.0.1/24` e gera um código de convite `flame://...`; os convidados recebem IPs de `10.77.0.2` a `10.77.0.254`.
- **Transporte pensado para jogos:** pacotes IPv4 trafegam por **datagramas QUIC não-confiáveis** (sem *head-of-line blocking*), com fallback automático em stream unidirecional caso algum pacote ultrapasse `max_datagram_size()`.
- **Roteamento completo:** suporta comunicação Host ↔ Convidado, Convidado ↔ Convidado (roteado pelo Host) e broadcast de sub-rede (`10.77.0.255`).
- **Relay opcional próprio:** aceita URL de servidor `iroh-relay` customizado, embutida automaticamente no código `flame://...`.

### Segurança e Controle no Host
- **Criptografia de ponta a ponta:** TLS 1.3 via Iroh com identidade criptográfica Ed25519 por peer.
- **Autenticação sem senha em texto claro:** desafio com *nonce* aleatório de 256 bits e prova **BLAKE3** comparada em tempo constante (`ct_eq_32`).
- **Proteções ativas no Host:** bloqueio de 60s após 5 senhas inválidas, *rate limit* de conexões, anti-spoofing estrito de IPv4 (`src == assigned_ip`), sanitização de apelidos, filtro de ruído UDP aleatório e ações de **Expulsar** / **Banir** na sessão.
- **Registro local exclusivo do Host:** o arquivo `host_registry.json` fica salvo **apenas no PC de quem abre a sala**, guardando o `EndpointId`, nome personalizado, histórico de conexões e **IP virtual fixo (sticky IP)** para cada amigo.

### Chat Refinado e Compartilhamento de Documentos
- **Chat da sala:** mensagens agrupadas por remetente com avatares, respostas com citação, reações clicáveis (`+1`, `GG`, `OK`), indicador ao vivo `"digitando..."` (expira em 4s) e cards inline para arquivos anexados.
- **Compartilhamento sob demanda:** ninguém baixa nada até clicar em **Baixar**. Suporta seletor nativo de arquivos e **arrastar-e-soltar (drag-and-drop)** direto na janela.
- **Streaming seguro e leve:** leitura/escrita em blocos de `64 KiB`, limite configurável de `5` a `500 MiB` (padrão `100 MiB`), sanitização contra *path traversal*, salvamento atômico com `.flamepart` (sem sobrescrever arquivos existentes) e verificação de integridade **BLAKE3**.

### Interface Gráfica Adaptativa e Temas
- **Barra lateral retrátil:** recolhida em `64 px` por padrão e expande suavemente em `160 ms` para `232 px` ao passar o mouse (ou pode ser fixada expandida nas Configurações).
- **3 modos de layout automáticos:**
  - `Desktop` (`>= 780×520`): barra lateral retrátil + painel unificado em 2 colunas.
  - `SquareCompact` (`460–779 px` de largura ou altura `< 520 px`): cabeçalho compacto + barra de navegação inferior persistente.
  - `MobileNarrow` (`< 460 px`): layout simplificado em coluna única com barra inferior.
- **Temas dinâmicos ao vivo:** **Escuro**, **Claro** e **Personalizado** (acento, fundo, superfície e presets rápidos), com **recoloração da logo em tempo real** a partir de [`others/logo-bw.svg`](./others/logo-bw.svg).

---

## Arquitetura

O motor de rede (`src/core/`) é totalmente separado da interface gráfica (`src/ui/`) e não importa `eframe` nem `egui`, permitindo reutilizar `flame_connect::core` diretamente em futuras versões CLI ou TUI.

```mermaid
flowchart LR
    UI["src/ui/ (eframe / egui)"] --> Engine["FlameEngine (src/core/mod.rs)"]
    Engine --> HostGuest["host.rs / guest.rs"]
    HostGuest --> TUN["tun.rs (flame0 / Wintun)"]
    HostGuest --> QUIC["transport.rs (Iroh QUIC)"]
    HostGuest --> Files["files.rs (Streams 64 KiB + BLAKE3)"]
    HostGuest --> MCLAN["mc_lan.rs (UDP 224.0.2.60:4445)"]
    HostGuest --> Sec["security.rs & storage.rs"]
```

| Diretório / Arquivo | Papel |
| :--- | :--- |
| [`src/core/`](./src/core/) | Motor VPN P2P, segurança, chat, transferência de arquivos, ponte LAN e persistência (independente de UI). |
| [`src/ui/`](./src/ui/) | Interface gráfica, sistema de temas dinâmicos, ícones vetoriais `1.5 px` e breakpoints responsivos. |
| [`others/`](./others/) | Identidade visual: [`logo.svg`](./others/logo.svg) (colorida) e [`logo-bw.svg`](./others/logo-bw.svg) (monocromática personalizável). |
| [`builds/linux/`](./builds/linux/) | Binário Linux compilado, pacote `.tar.gz` e scripts `instalar.sh` / `rodar.sh`. |
| [`builds/windows/`](./builds/windows/) | Launcher UAC `start-flame-connect.bat` e script de cross-compilação `build-windows.sh`. |

---

## Instalação e uso

### Linux (Arch Linux / Omarchy)

**Com o pacote pronto em `builds/linux/`:**

```bash
./builds/linux/instalar.sh
flame-connect
```

O script instala o binário em `~/.local/bin/flame-connect`, aplica `setcap cap_net_admin+eip` (dispensando `sudo` no dia a dia) e libera a interface `flame0` no `ufw` se o firewall estiver ativo. Para testar sem instalar:

```bash
./builds/linux/rodar.sh
```

> [!IMPORTANT]
> Se o firewall `ufw` estiver ativo no PC do Host, é obrigatório liberar o tráfego de entrada na interface virtual para que seus amigos conectem ao Minecraft sem *timeout*:
> `sudo ufw allow in on flame0`

### Windows (x64)

1. Gere o pacote Windows a partir do Arch Linux (ou compile nativamente no Windows com `cargo build --release`):

```bash
sudo pacman -S mingw-w64-gcc
./builds/windows/build-windows.sh
```

2. Envie o arquivo `builds/windows/flame-connect-windows-x64.zip` para o amigo no Windows.
3. No Windows, extraia `flame-connect.exe`, `wintun.dll` e `start-flame-connect.bat` na **mesma pasta** e abra pelo **`start-flame-connect.bat`** (ele solicita permissão de Administrador automaticamente para criar o adaptador Wintun).

### Como jogar Minecraft

1. O **Host** abre o Flame Connect, clica em **Criar rede virtual** e depois em **Copiar convite**.
2. Os **amigos** clicam em **Entrar em Rede**, colam o código `flame://...` e conectam.
3. No Minecraft Java Edition:
   - **Automático:** o dono do mundo aperta `Esc` → **Abrir para LAN**; o mundo aparece no painel **Jogos LAN** e no menu Multiplayer dos amigos como `[Flame Nome] Nome do Mundo`.
   - **Conexão Direta:** informe `10.77.0.1:<porta>` (ex.: `10.77.0.1:25565` para servidor dedicado ou a porta exibida no chat ao abrir para LAN).

---

## Configurações e arquivos locais

Todas as preferências podem ser ajustadas no menu **Configurações** (botão no rodapé da barra lateral ou na barra inferior em telas compactas), sem desconectar da sala ativa.

| Configuração | Padrão | Intervalo / Opções |
| :--- | :--- | :--- |
| Tema | `Escuro` | `Escuro`, `Claro`, `Personalizado` (com cor do ícone via `logo-bw.svg`) |
| Limite de banda para arquivos | `Ilimitado (0)` | `0`, `5`, `10`, `25`, `50 MB/s` |
| MTU da interface virtual | `1140` | `576` a `1420` (presets `1140`, `1280`, `1400`) |
| Ponte LAN do Minecraft | `Ativada` | Ativa/desativa listener multicast UDP `224.0.2.60:4445` |
| Tamanho máximo por arquivo | `100 MiB` | `5` a `500 MiB` |
| Barra lateral | `Retrátil` | Retrátil ao passar o mouse (`64→232 px`) ou sempre expandida |

**Onde os dados ficam salvos:**

- **Linux:** configurações em `~/.config/flame-connect/profile.json`, registro do Host em `~/.config/flame-connect/host_registry.json`, downloads em `~/Downloads/FlameConnect/`.
- **Windows:** configurações em `%APPDATA%\FlameConnect\profile.json`, registro do Host em `%APPDATA%\FlameConnect\host_registry.json`, downloads em `%USERPROFILE%\Downloads\FlameConnect\`.

---

## Desenvolvimento

<details>
<summary><strong>Compilar a partir do código-fonte e rodar testes</strong></summary>

Requer toolchain Rust estável (`cargo`, `rustc`, `clippy`) e bibliotecas de janela do sistema no Linux (Wayland/X11 + OpenGL/EGL).

```bash
# Verificar lints sem avisos
cargo clippy --all-targets -- -D warnings

# Rodar todos os testes unitários e E2E (chat, segurança, roteamento e arquivos BLAKE3)
cargo test

# Compilar binário otimizado de release
cargo build --release
```

</details>

## Licença

Distribuído sob a licença **MIT**. Veja [`LICENSE`](./LICENSE) para mais detalhes.
