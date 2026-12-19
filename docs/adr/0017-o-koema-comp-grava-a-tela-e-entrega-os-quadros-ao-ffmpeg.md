# 0017: O Koema Comp desenha os quadros da gravação e os entrega a um `ffmpeg` filho

Data: 2026-12-17
Status: aceita

## Contexto

A imagem da tela só existe no Koema Comp: nenhum aplicativo vê os protocolos de captura (só o `xdg-desktop-portal-wlr`, que serve a Tela compartilhada). A Gravação de tela pedida pelo dono é de uma área ou de um monitor inteiro, com o ponteiro e o som do computador, num arquivo que o celular e os aplicativos de mensagem toquem (MP4 com H.264 e AAC), sem que a imagem passe a nenhum programa de fora.

## Decisão

- O Koema Comp desenha o monitor (ou a área) ele mesmo, a 30 ou 60 quadros por segundo (a barra escolhe; as teclas diretas usam 30), com o ponteiro e sem a barra de captura, o escurecimento e o contorno, e escreve os quadros brutos na entrada padrão de um `/usr/bin/ffmpeg` filho. O `ffmpeg` codifica (`libx264`, perfil Main, sem quadros B, `yuv420p`), pega o som do servidor Pulse do PipeWire, mistura e escreve.
- Os quadros passam por uma fila pequena até uma thread que escreve; o relógio é dessa thread: um quadro para cada 1/30 (ou 1/60) de segundo do relógio de parede (o último de novo quando não há nada novo). O `ffmpeg` conta o vídeo bruto lido de um pipe pelo número de quadros, o som pelo relógio de parede: um quadro atrasado ou perdido faria a imagem se afastar do som para sempre. O `ffmpeg` recebe o vídeo estampado pela chegada (`-use_wallclock_as_timestamps 1`), no mesmo relógio do som.
- Durante a gravação o arquivo é um Matroska escondido, que toca mesmo se o Koema Comp morrer; ao parar vira `.mp4` com o índice no começo, sem nunca existir um `.mp4` pela metade.
- O `ffmpeg` filho morre com o Koema Comp (`PR_SET_PDEATHSIG` e a morte do filho quando o estado se desfaz).
- O programa é sempre o `/usr/bin/ffmpeg`, pelo caminho completo: nenhuma variável de ambiente nem opção põe outro no lugar. Só os testes, por dentro, trocam-no por um substituto.

## Alternativas

| Jeito | Por que não |
|---|---|
| `wf-recorder` ou outro gravador de tela pelo `wlr-screencopy` | Abriria os protocolos de captura a um programa de fora, que o Koema Comp fecha de propósito; o gravador teria de ser reconhecido como a única exceção, como o `xdg-desktop-portal-wlr`, e o contorno, a barra e o bloqueio da sessão ficariam por conta dele |
| O portal e o PipeWire (`ScreenCast`) com o GStreamer | Acrescenta janela de permissão a uma ação do próprio sistema, trocaria o ffmpeg por onze megabytes de plugins que a imagem não tem e não tem o ponteiro nem o contorno sob nosso controle |
| Codificador em Rust dentro do Koema Comp | Um codificador H.264 e um muxer de MP4 dentro do compositor, e uma falha deles derrubaria a sessão |
| Gravar em WebM, com os formatos livres de vídeo e de som | Os aplicativos de mensagem não o tocam; fica para uma opção futura |
| Codificar por hardware (VAAPI, NVENC) | Cada fabricante pede um teste em equipamento real; o `libx264` funciona em todos |

## Consequências

- O `ffmpeg` passa a ser dependência do pacote do Koema Comp, e não só algo que o Firefox traz por acaso. Os codificadores H.264 e AAC são os que o Arch já entrega.
- O custo do quadro é do Koema Comp (desenhar o que mudou e ler a área); o da codificação é do filho, que o sistema agenda à parte e que o Koema Comp nunca espera.
- Enquanto o `ffmpeg` filho é um processo, ele pode ficar preso: o Koema Comp o encerra por sinal e, passado o prazo, o mata.
- O microfone ligado aparece no Widget de privacidade como qualquer uso do microfone. O som do computador é o monitor de uma saída, que o Widget já não conta como microfone.
- Um Koema Comp que morre deixa um Matroska escondido, que o início seguinte termina.
