# Molde

**Reduce los triángulos de un modelo 3D y comprueba cómo se mueve antes de exportarlo.**

Molde es una herramienta local escrita en Rust. Puedes abrir un GLB denso generado con IA, elegir una calidad y comparar la animación original con la optimizada. El editor web utiliza WebAssembly en tu dispositivo. No necesitas una cuenta ni subir el modelo.

[Abrir Molde](https://molde3d.iaen.es/) · [Probar con Mimo](https://molde3d.iaen.es/editor/?lang=es&example=mimo) · [Descargar la beta](https://github.com/IAnMove/molde-3d/releases/tag/v0.1.0-beta.5) · [English](README.md)

![Las dos versiones de Mimo se mueven en paralelo en el editor](docs/scenes.png)

## Elige la herramienta

| Uso | Descarga |
| --- | --- |
| GLB animados, personajes con esqueleto y objetos estáticos | [Molde-Scenes.html](https://github.com/IAnMove/molde-3d/releases/download/v0.1.0-beta.5/Molde-Scenes.html) |
| Reconstrucción de objetos rígidos, errores y niveles de detalle | [Molde-Studio.html](https://github.com/IAnMove/molde-3d/releases/download/v0.1.0-beta.5/Molde-Studio.html) |
| Los dos editores, escritorio y línea de comandos en Windows x64 | [ZIP para Windows](https://github.com/IAnMove/molde-3d/releases/download/v0.1.0-beta.5/Molde-Windows-x86_64.zip) |
| Los dos editores, escritorio y línea de comandos en Ubuntu x64 | [Paquete para Ubuntu](https://github.com/IAnMove/molde-3d/releases/download/v0.1.0-beta.5/Molde-Ubuntu-x86_64.tar.gz) |

**Para un personaje usa Molde-Scenes.html.** Descarga el archivo, ábrelo en un navegador moderno con WebGL 2. La primera vez sigue el idioma del navegador. Puedes elegir español o inglés. En el móvil, **Descargar GLB** permanece arriba incluso al ampliar el visor. Funciona sin conexión. Puedes generar el robot animado Mimo desde la pantalla inicial.

**Recupera tu último GLB.** Por defecto, el editor web guarda en este navegador una sola salida verificada y sus mediciones. Después de recargar, busca **Último resultado** en la portada o en el editor para descargarlo, verlo en 3D o borrar la copia. El original solo se mantiene en la comparación abierta. Procesar otro archivo con éxito sustituye la salida guardada. Puedes desmarcar **Guardar el último GLB optimizado en este navegador** antes de procesar. En el HTML descargado, el guardado es opcional y depende de la compatibilidad del navegador con archivos locales. Conserva tus propias descargas, sobre todo en modo privado o en equipos compartidos. Cambiar de sitio o navegador, borrar los datos del sitio o quedarse sin espacio puede impedir la recuperación.

Descomprime el paquete de escritorio. En Windows abre `Molde.exe` para el estudio de objetos rígidos o usa `molde-cli.exe --help`. En Ubuntu ejecuta `./molde gui` o `./molde --help`. La interfaz nativa necesita un escritorio gráfico y OpenGL. El procesamiento por consola puede ejecutarse en CPU. Define `MOLDE_LANG=es` o `MOLDE_LANG=en` para elegir idioma al inicio. Algunos diagnósticos internos y campos de informe tienen un único idioma.

## Prueba con un modelo generado por IA

1. Guarda una copia del original. Exporta un GLB 2.0 sin comprimir con las imágenes y un único búfer dentro del archivo.
2. Empieza por **Equilibrada**. Usa **Detalle alto** para primeros planos o **Distancia · LOD** para objetos lejanos.
3. Revisa cada clip desde varios ángulos. Cambia entre texturas y malla. Fíjate en cara, dedos, pies, costuras y agarres. Comprueba el resultado a la distancia de cámara del juego.
4. Abre **Datos** para comparar triángulos y tamaño. Exporta el GLB con otro nombre y comprueba las transiciones y los accesorios en tu motor.

El porcentaje objetivo indica cuántos triángulos intentas **conservar**. Los límites de error pueden hacer que se conserven más caras o incluso el original. Empieza por un archivo pequeño si tu dispositivo tiene poca memoria.

### Menos triángulos y texturas más pequeñas

- **Auto · Menos caras** busca por debajo del objetivo inicial con los límites de Equilibrada. En primeros planos pueden cambiar detalles como las gafas o las arrugas.
- **Auto · 768 px** ajusta el error muestreado en reposo a una diagonal de 768 px. También estima normales suaves para esculturas rígidas compatibles que carecen de ellas. Desactiva el suavizado si hay aristas duras.
- **Móvil · Auto + 1K** usa los límites de Auto y trata de reducir las texturas RGB compatibles. Puede cambiar el aspecto. El informe indica cuánto espacio se ha ahorrado.

**Priorizar una zona.** Tras elegir un GLB, abre esta opción y toca el modelo. Arrastra para girar y amplía con la rueda o dos dedos. Ajusta el radio de la zona verde. La selección se mantiene al cerrar el panel y se borra al cambiar de archivo. Molde asigna más importancia a esa zona, así que otras partes pueden perder detalle. Con Auto puede variar el total de triángulos. La vista previa necesita WebGL 2 y memoria para abrir el original.

En la consola, `--focus 0:0:42:8` elige la malla 0, la primitiva 0 y el vértice 42 del original con un radio del 8 % de la diagonal local. Los índices empiezan en cero. Solo se puede seleccionar una zona. La prioridad baja suavemente con la distancia en la pose de reposo y afecta a todas las instancias de esa primitiva, incluidas capas cercanas. Los límites de geometría y animación siguen activos.

Equilibrada sigue siendo el ajuste inicial. La reducción de texturas es opcional. Al reempaquetar un GLB reducido sin extensiones, el motor puede retirar accesores sin referencias. Sus índices pueden cambiar. Para comparar animaciones hay que leer los datos a los que apuntan. El cálculo local funciona en CPU sin CUDA ni servicios externos.

### Un ejemplo real

En Iria, la guardia generada por IA que puedes elegir en el [comparador](https://molde3d.iaen.es/), Equilibrada pasó de **26.893 a 3.296 triángulos**, con 24 huesos y 4 clips. La desviación máxima observada en 1.237 poses fue del 0,6486 % de la diagonal de referencia. La diferencia media de silueta en reposo fue del 1,00 %. El archivo pasó de 4.456.208 a 3.595.268 bytes. El personaje del vídeo queda fuera de esta distribución.

El ejemplo incluido **Mimo** permite repetir una prueba independiente. En la beta pasó de 11.208 a 3.242 triángulos con 4 huesos y 2 clips en Equilibrada. La prueba de idioma valida la descarga con el validador glTF de Khronos. Los resultados dependen del modelo. Los FPS también dependen de la escena, los materiales y el dispositivo.

## Cómo funciona

- **Escenas animadas.** El motor contrae aristas con una métrica de error cuadrático y controles de topología, costuras, silueta y movimiento. Mantiene los datos de escena compatibles y puede volver a intentar la reducción incluyendo poses difíciles. No crea esqueletos o animaciones que falten.
- **Objetos rígidos.** La ruta experimental detecta planos, ajusta primitivas y reconstruye regiones con fronteras compartidas y refinamiento por error. Permite comparar con QEM convencional a igual número de triángulos. El importador nativo acepta OBJ, STL, PLY, GLB y glTF.
- **Validación.** Las métricas muestrean distancias en ambos sentidos, normales, silueta y topología. El estudio permite buscar cotas continuas con un límite de trabajo. Algunas quedan sin resolver. El muestreo puede pasar por alto defectos locales.

![Comparación de una brida generada por el estudio de escritorio](docs/studio.png)

### Límites de la beta

En escenas usa primitivas triangulares sin comprimir, con un máximo de cuatro influencias por vértice y animación lineal o por pasos de traslación, rotación y escala. Pueden rechazarse los pesos animados de morph targets, las curvas cúbicas, Draco, la geometría comprimida y ciertas extensiones. Revisa costuras UV, sombras, partes finas, deformaciones y colisiones. Las rutas de escenas y de reconstrucción estática tienen objetivos distintos.

[Fundamentos y mediciones](docs/METHODS.md) · [Compilación y pruebas](BUILD.md) · [Ejemplos de consola](README.md#command-line)

## Contribuciones y licencia

Al comunicar un fallo, incluye formato de entrada, ajuste, recuento de triángulos, versión del navegador o sistema y la primera pose o cámara en la que se aprecia. Si el modelo es confidencial, intenta reproducir el problema con un ejemplo sintético.

Idea original de **Sol**. Publicado por **IAnMove** con [licencia MIT](LICENSE). Las bibliotecas y las fuentes mantienen sus [licencias propias](THIRD_PARTY_NOTICES.txt). Las imágenes, vídeos y modelos del juego que aparecen en la web de demostración quedan fuera de esta distribución.
