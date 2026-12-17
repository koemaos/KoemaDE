# 0002: O Koema Comp é código próprio sobre o Smithay, não um fork

Data: 2026-11-23
Status: aceita

## Contexto

O Smithay é uma biblioteca de peças, não um compositor pronto. As alternativas eram partir de um fork do cosmic-comp ou do niri, que já entregam XWayland, multi-monitor e gerência de janelas.

## Decisão

O Koema Comp é escrito do zero sobre o Smithay, a partir do exemplo mínimo `smallvil`. O niri e o cosmic-comp servem de consulta, sem cópia de código.

## Por quê

- O diferencial do projeto está no renderizador (Efeitos de Fundo, animações ligadas à Ilha e à Barra de Tarefas) e no modelo de janelas do Komorebi, as partes que um fork mais atrapalharia.
- Não há upstream para acompanhar nem do qual divergir.

## Custo aceito

O básico (XWayland, multi-monitor, arrastar e redimensionar janelas) demora mais a ficar pronto do que num fork.
